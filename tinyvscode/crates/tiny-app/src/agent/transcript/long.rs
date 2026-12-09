//! Page exceptionally long messages without passing megabytes to the font layout each frame.
use crate::agent::acp::{ChatEntry, chat_text::Role};
use crate::shell::smoke::publish_button;
use egui::{Label, RichText, Ui};

const PAGE_BYTES: usize = 8192;

fn pages(text: &str) -> usize {
    text.len().div_ceil(PAGE_BYTES).max(1)
}

fn page(entries: &[ChatEntry], mut page: usize) -> &str {
    for text in entries.iter().filter_map(ChatEntry::text_segment) {
        let count = pages(text);
        if page < count {
            let start = text.floor_char_boundary(page * PAGE_BYTES);
            let end = text.floor_char_boundary(((page + 1) * PAGE_BYTES).min(text.len()));
            return &text[start..end];
        }
        page -= count;
    }
    ""
}

pub(super) fn show(ui: &mut Ui, entries: &[ChatEntry]) {
    let role = entries[0].role();
    if role == Some(Role::Thought) {
        show_pages(ui, entries, "Reasoning");
    } else {
        show_pages(
            ui,
            entries,
            if role == Some(Role::User) {
                "Message"
            } else {
                "Reply source"
            },
        );
    }
}

fn show_pages(ui: &mut Ui, entries: &[ChatEntry], title: &str) {
    let id = ui.make_persistent_id("source-page");
    let count: usize = entries
        .iter()
        .filter_map(ChatEntry::text_segment)
        .map(pages)
        .sum();
    let mut selected = ui
        .data(|d| d.get_temp::<usize>(id))
        .unwrap_or_default()
        .min(count - 1);
    let retained_only = matches!(entries[0], ChatEntry::Continuation { .. });
    if retained_only {
        ui.weak("Earlier text is outside the displayed history.");
    }
    ui.horizontal_wrapped(|ui| {
        ui.strong(title);
        if ui
            .add_enabled(selected > 0, egui::Button::new("Previous"))
            .clicked()
        {
            selected -= 1;
        }
        ui.label(format!("Page {} of {count}", selected + 1));
        if ui
            .add_enabled(selected + 1 < count, egui::Button::new("Next"))
            .clicked()
        {
            selected += 1;
        }
        let last = ui.add_enabled(selected + 1 < count, egui::Button::new("Last page"));
        publish_button(ui.ctx(), "Last page", last.rect);
        if last.clicked() {
            selected = count - 1;
        }
        let copy_label = if retained_only {
            "Copy retained text"
        } else {
            "Copy message"
        };
        if entries[0].role() != Some(Role::Agent) && ui.small_button(copy_label).clicked() {
            ui.ctx()
                .copy_text(entries.iter().filter_map(ChatEntry::text_segment).collect());
        }
    });
    ui.data_mut(|d| d.insert_temp(id, selected));
    egui::ScrollArea::vertical()
        .id_salt(("source-body", selected))
        .max_height((ui.clip_rect().height() * 0.6).max(48.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add(
                Label::new(RichText::new(page(entries, selected)))
                    .wrap()
                    .selectable(true),
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_preserve_utf8_at_both_page_and_chunk_boundaries() {
        let text = format!("{}🦀fin", "x".repeat(PAGE_BYTES - 1));
        let entries = [
            ChatEntry::User(text.clone()),
            ChatEntry::Continuation {
                role: Role::User,
                state: crate::agent::acp::chat_text::ReplyState::Complete,
                text: text.clone(),
            },
        ];
        let joined: String = (0..4).map(|n| page(&entries, n)).collect();
        assert_eq!(joined, text.repeat(2));
    }
}
