//! Let the reader inspect an expanding disclosure without the stream pulling it off screen.
use egui::{Align, Id, Layout, Ui, UiBuilder};
use tiny_ui::design;

use crate::shell::smoke::publish_button;

pub(super) fn inspect(ui: &Ui, chat: Id, row: Id, expanded: bool) {
    let key = chat.with("reading-disclosure");
    ui.data_mut(|data| {
        if expanded {
            data.insert_temp(key, row);
        } else if data.get_temp::<Id>(key) == Some(row) {
            data.remove::<Id>(key);
        }
    });
}

pub(in crate::agent) fn show(ui: &mut Ui, chat: Id, follow_tail: bool, body: impl FnOnce(&mut Ui)) {
    let key = chat.with("reading-disclosure");
    let resume = chat.with("resume-latest");
    let (holding, jump) = ui.data_mut(|data| {
        let jump = data.remove_temp::<bool>(resume).unwrap_or(false);
        if jump {
            data.remove::<Id>(key);
        }
        (data.get_temp::<Id>(key).is_some(), jump)
    });
    let rect = ui.available_rect_before_wrap();
    let mut reader = ui.new_child(
        UiBuilder::new()
            .id_salt(chat.with("scroll-reader"))
            .max_rect(rect),
    );
    reader.shrink_clip_rect(rect);
    let output = tiny_ui::scroll::vertical()
        .id_salt(if follow_tail {
            chat
        } else {
            chat.with("starters")
        })
        .stick_to_bottom(follow_tail && !holding)
        .animated(!jump)
        .auto_shrink(false)
        .show(&mut reader, |ui| {
            // Leave a gutter between card borders and the floating scroll thumb.
            ui.set_max_width((ui.available_width() - 2.0 * design::UNIT).max(0.0));
            body(ui);
            if follow_tail && jump {
                // egui clamps the requested delta at the end and sticks there on later frames.
                ui.scroll_with_delta_animation(
                    egui::vec2(0.0, -ui.min_rect().height()),
                    egui::style::ScrollAnimation::none(),
                );
            }
        });
    let below =
        output.content_size.y - output.inner_rect.height() - output.state.clamped_offset().y > 2.0;
    if follow_tail && below {
        follow_button(ui, chat, output.inner_rect, resume);
    }
}

fn follow_button(ui: &mut Ui, chat: Id, mut rect: egui::Rect, resume: Id) {
    // Overlay the control so appearing or disappearing never moves the transcript.
    rect.max.y -= design::UNIT;
    rect.min.y = (rect.max.y - design::ROW).max(rect.min.y);
    let mut overlay = ui.new_child(
        UiBuilder::new()
            .id_salt(chat.with("follow-latest"))
            .max_rect(rect)
            .layout(Layout::top_down(Align::Center)),
    );
    let button = overlay.small_button("Follow latest ↓");
    design::focus_ring(&overlay, &button);
    publish_button(ui.ctx(), "Follow latest", button.rect);
    if button.clicked() {
        ui.data_mut(|data| data.insert_temp(resume, true));
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

    #[test]
    fn scrolling_back_keeps_the_reader_in_place_and_follow_reattaches() {
        let ctx = tiny_ui::typeface::test_context();
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let render = |lines, step, events| {
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(240.0, 180.0))),
                    time: Some(f64::from(step) / 10.0),
                    events,
                    ..RawInput::default()
                },
                |ui| {
                    show(ui, ui.make_persistent_id("wheel-chat"), true, |ui| {
                        for n in 0..lines {
                            ui.label(format!("Streamed detail {n}"));
                        }
                    });
                },
            );
            let labels = output
                .shapes
                .iter()
                .filter_map(|shape| {
                    let Shape::Text(text) = &shape.shape else {
                        return None;
                    };
                    let center = text.visual_bounding_rect().center();
                    shape
                        .clip_rect
                        .contains(center)
                        .then(|| (text.galley.text().to_owned(), center))
                })
                .collect::<Vec<_>>();
            output.drop_without_applying_deltas();
            labels
        };
        let labels = |rows: &[(String, Pos2)]| {
            rows.iter()
                .filter_map(|(text, _)| text.starts_with("Streamed detail").then_some(text.clone()))
                .collect::<Vec<_>>()
        };
        render(35, 0, vec![]);
        let latest = render(35, 1, vec![]);
        assert!(labels(&latest).contains(&"Streamed detail 34".into()));
        render(
            35,
            2,
            vec![
                Event::PointerMoved(egui::pos2(80.0, 90.0)),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, 125.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Trackpad,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        for step in 3..12 {
            render(35, step, vec![]);
        }
        let reading = render(35, 12, vec![]);
        assert!(!labels(&reading).contains(&"Streamed detail 34".into()));
        let follow = reading
            .iter()
            .find(|(text, _)| text.starts_with("Follow latest"))
            .expect("manual scrolling offers Follow latest")
            .1;
        let grown = render(50, 13, vec![]);
        assert_eq!(labels(&grown), labels(&reading));
        for (step, pressed) in [(14, true), (15, false)] {
            render(
                50,
                step,
                vec![
                    Event::PointerMoved(follow),
                    Event::PointerButton {
                        pos: follow,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        render(50, 16, vec![]);
        let resumed = render(50, 17, vec![]);
        assert!(labels(&resumed).contains(&"Streamed detail 49".into()));
        assert!(
            !resumed
                .iter()
                .any(|(text, _)| text.starts_with("Follow latest"))
        );
        render(65, 18, vec![]);
        assert!(labels(&render(65, 19, vec![])).contains(&"Streamed detail 64".into()));
    }

    #[test]
    fn expanding_in_a_short_dock_keeps_the_header_in_reach_as_reasoning_grows() {
        let ctx = tiny_ui::typeface::test_context();
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let render = |lines, events| {
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(220.0, 140.0))),
                    events,
                    ..RawInput::default()
                },
                |ui| {
                    let id = ui.make_persistent_id("test-chat");
                    show(ui, id, true, |ui| {
                        ui.label("Question");
                        super::super::thinking::show(
                            ui,
                            id,
                            true,
                            (Color32::GRAY, Color32::WHITE),
                            (Color32::BLUE, Color32::LIGHT_BLUE),
                            "",
                            |ui| {
                                for n in 0..lines {
                                    ui.label(format!("Streamed detail {n}"));
                                }
                            },
                        );
                    });
                },
            );
            let visible = output
                .shapes
                .iter()
                .filter_map(|shape| {
                    let Shape::Text(text) = &shape.shape else {
                        return None;
                    };
                    let center = text.visual_bounding_rect().center();
                    shape
                        .clip_rect
                        .contains(center)
                        .then(|| (text.galley.text().to_owned(), center))
                })
                .collect::<Vec<_>>();
            output.drop_without_applying_deltas();
            visible
        };
        let rows = render(1, vec![]);
        let header = rows.iter().find(|(text, _)| text == "Thinking…").unwrap().1;
        for pressed in [true, false, true, false] {
            render(
                1,
                vec![
                    Event::PointerMoved(header),
                    Event::PointerButton {
                        pos: header,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        for lines in [4, 16, 64] {
            let rows = render(lines, vec![]);
            assert!(rows.iter().any(|(text, _)| text == "Thinking…"));
        }
        let rows = render(64, vec![]);
        let latest = rows
            .iter()
            .find(|(s, _)| s.starts_with("Follow latest"))
            .unwrap()
            .1;
        for pressed in [true, false] {
            render(
                64,
                vec![
                    Event::PointerMoved(latest),
                    Event::PointerButton {
                        pos: latest,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        // The scroll area applies the new offset at layout end and paints it next frame.
        render(64, vec![]);
        let rows = render(64, vec![]);
        assert!(
            rows.iter().any(|(text, _)| text == "Streamed detail 63"),
            "{rows:?}"
        );
    }
}
