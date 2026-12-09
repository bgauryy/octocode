//! Let the reader inspect an expanding disclosure without the stream pulling it off screen.
use egui::{Align, Id, Layout, ScrollArea, Ui, UiBuilder};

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

pub(in crate::agent) fn show(ui: &mut Ui, chat: Id, body: impl FnOnce(&mut Ui)) {
    let key = chat.with("reading-disclosure");
    let holding = ui.data(|data| data.get_temp::<Id>(key).is_some());
    let mut rect = ui.available_rect_before_wrap();
    let mut resume = false;
    if holding
        && ui.data(|data| {
            data.get_temp::<bool>(chat.with("more-below"))
                .unwrap_or(false)
        })
    {
        let mut bar = rect;
        bar.min.y = (bar.max.y - 26.0).max(bar.min.y);
        rect.max.y = bar.min.y;
        let mut bar_ui = ui.new_child(
            UiBuilder::new()
                .id_salt(chat.with("follow-bar"))
                .max_rect(bar)
                .layout(Layout::right_to_left(Align::Center)),
        );
        let latest = bar_ui.small_button("Follow latest ↓");
        publish_button(ui.ctx(), "Follow latest", latest.rect);
        if latest.clicked() {
            ui.data_mut(|data| data.remove::<Id>(key));
            resume = true;
        }
    }
    let mut reader = ui.new_child(
        UiBuilder::new()
            .id_salt(chat.with("scroll-reader"))
            .max_rect(rect),
    );
    reader.shrink_clip_rect(rect);
    let output = ScrollArea::vertical()
        .id_salt(chat)
        .stick_to_bottom(!holding || resume)
        .auto_shrink(false)
        .show(&mut reader, |ui| {
            body(ui);
            if resume {
                ui.scroll_to_cursor_animation(
                    Some(Align::BOTTOM),
                    egui::style::ScrollAnimation::none(),
                );
            }
        });
    let below =
        output.content_size.y - output.inner_rect.height() - output.state.clamped_offset().y > 2.0;
    ui.data_mut(|data| data.insert_temp(chat.with("more-below"), below));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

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
                    show(ui, id, |ui| {
                        ui.label("Question");
                        super::super::thinking::show(
                            ui,
                            id,
                            true,
                            (Color32::GRAY, Color32::WHITE),
                            (Color32::BLUE, Color32::LIGHT_BLUE),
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
        for pressed in [true, false] {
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
