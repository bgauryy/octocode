//! A chat code fence keeps the language and the copy action above its selectable source.
use egui::{Align, Id, Layout, Rect, Ui, UiBuilder, text::LayoutJob, vec2};

use tiny_ui::{design, icons};

pub(super) const HEIGHT: f32 = design::toolbar::TARGET;

pub(super) struct Header {
    pub(super) tag: String,
    pub(super) trailing_lf: bool,
}

impl Header {
    fn source(&self, jobs: &[LayoutJob]) -> String {
        let mut source = String::new();
        for (index, job) in jobs.iter().enumerate() {
            if index > 0 {
                source.push('\n');
            }
            source.push_str(&job.text);
        }
        if self.trailing_lf {
            source.push('\n');
        }
        source
    }

    pub(super) fn show(&self, ui: &mut Ui, card: Rect, id: Id, jobs: &[LayoutJob]) {
        let rect = Rect::from_min_size(card.min, vec2(card.width(), HEIGHT));
        if !ui.is_rect_visible(rect) {
            return;
        }
        let inset = rect.shrink2(vec2(design::UNIT, 0.0));
        let mut bar = ui.new_child(
            UiBuilder::new()
                .id_salt(id)
                .max_rect(inset)
                .layout(Layout::right_to_left(Align::Center)),
        );
        bar.shrink_clip_rect(inset);
        let copied = design::motion::flashing(ui, id);
        let button = design::toolbar::icon(
            &mut bar,
            if copied { icons::CHECK } else { icons::FILES },
            "Copy code",
        );
        if button.clicked() {
            ui.ctx().copy_text(self.source(jobs));
            design::motion::flash(ui, id);
        }
        let left = inset.left() + design::UNIT;
        let width = (button.rect.left() - left).max(0.0);
        let galley = design::label_galley(
            ui,
            &self.tag,
            design::SMALL,
            ui.visuals().weak_text_color(),
            width,
        );
        design::paint_left(ui, inset, left, galley);
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), design::soft_line(ui));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_preserves_chunk_boundaries_indentation_and_final_newline() {
        let samples = ["let first = 1;", "    second()"];
        let jobs =
            samples.map(|s| LayoutJob::single_section(s.into(), egui::TextFormat::default()));
        for (trailing_lf, end) in [(false, ""), (true, "\n")] {
            let header = Header {
                tag: "rust".into(),
                trailing_lf,
            };
            assert_eq!(header.source(&jobs), format!("{}{end}", samples.join("\n")));
        }
    }
    #[test]
    fn clicking_copy_in_a_wrapped_chat_fence_copies_its_source_once() {
        use crate::markdown::chat::{ChatContent, Folder};
        use egui::{Event, Modifiers, OutputCommand, PointerButton, Pos2, RawInput};
        let ctx = tiny_ui::typeface::test_context();
        let mut view = super::super::MdView::default();
        let mut chat = ChatContent {
            folder: Folder::Worktree(std::path::PathBuf::new()),
            clicked: None,
        };
        let source = "    let checks = [first, second, third, fourth, fifth];
";
        let markdown = format!(
            "```rust
{source}```"
        );
        let mut frame = |events| {
            let mut button = Pos2::ZERO;
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(190.0, 180.0))),
                    events,
                    ..RawInput::default()
                },
                |ui| {
                    let card = view.show_chat(ui, 1, &markdown, &|_| None, &mut chat).rect;
                    button = card.right_top() + vec2(-design::UNIT - HEIGHT / 2.0, HEIGHT / 2.0);
                },
            );
            let copied = output
                .platform_output
                .commands
                .iter()
                .filter_map(|c| match c {
                    OutputCommand::CopyText(text) => Some(text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            output.drop_without_applying_deltas();
            (button, copied)
        };
        let (pos, _) = frame(vec![]);
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(pos), click(true)]);
        assert_eq!(frame(vec![click(false)]).1, [source]);
    }
}
