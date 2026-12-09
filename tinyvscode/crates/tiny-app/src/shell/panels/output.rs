//! A result tab (a plugin's output, a report): plain text, drawn by visible rows when long.

use eframe::egui::{self, RichText, ScrollArea, Ui};

use tiny_ui::design;

/// Where `text` is, how long it is, and a hash of its two ends.
type TextKey = (usize, usize, u64);

/// Names `text` without reading all of it. A result's text is set once, so its place in
/// memory, its length and its first and last bytes tell it from any other; hashing the whole
/// of it on every frame cost a pass over megabytes of output.
fn text_key(text: &str) -> TextKey {
    const END: usize = 64;
    let bytes = text.as_bytes();
    let ends = (
        &bytes[..bytes.len().min(END)],
        &bytes[bytes.len().saturating_sub(END)..],
    );
    (text.as_ptr().addr(), text.len(), egui::util::hash(ends))
}

const VIRTUALIZE_OVER: usize = 16 * 1024;

/// Shows a result tab's text: as one label while it is short, by visible rows above
/// [`VIRTUALIZE_OVER`].
pub(super) fn output_content(ui: &mut Ui, text: &str, active: usize) {
    ui.add_space(design::UNIT);
    if text.len() <= VIRTUALIZE_OVER {
        ScrollArea::both()
            .id_salt(("output", active))
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(RichText::new(text).monospace())
                        .selectable(true)
                        .extend(),
                );
            });
    } else {
        let cache_id = egui::Id::unique(("output-line-spans", active));
        let key = text_key(text);
        let spans: std::sync::Arc<Vec<(usize, usize)>> = ui
            .data(|d| {
                d.get_temp::<(TextKey, std::sync::Arc<Vec<(usize, usize)>>)>(cache_id)
                    .filter(|(k, _)| *k == key)
                    .map(|(_, s)| s)
            })
            .unwrap_or_else(|| {
                let mut built = Vec::new();
                let mut start = 0usize;
                for raw in text.split('\n') {
                    let line = raw.strip_suffix('\r').unwrap_or(raw);
                    built.push((start, start + line.len()));
                    start += raw.len() + 1;
                }
                if text.ends_with('\n') && built.last().is_some_and(|(a, b)| a == b) {
                    built.pop();
                }
                let arc = std::sync::Arc::new(built);
                ui.data_mut(|d| d.insert_temp(cache_id, (key, std::sync::Arc::clone(&arc))));
                arc
            });
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.fonts_mut(|fonts| fonts.row_height(&font)) + 2.0;
        let previous = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        let config = tiny_ui::list::ListConfig::new(
            egui::Id::unique(("output", active)),
            row_h,
            spans.len(),
        )
        .horizontal(true);
        tiny_ui::list::virtual_list_with(ui, config, |ui, range| {
            for &(start, end) in &spans[range] {
                let line = text.get(start..end).unwrap_or_default();
                let shown = if line.len() > 4096 {
                    &line[..line.floor_char_boundary(4096)]
                } else {
                    line
                };
                ui.add_sized(
                    [ui.available_width(), row_h],
                    egui::Label::new(RichText::new(shown).monospace())
                        .selectable(true)
                        .extend(),
                );
            }
        });
        ui.spacing_mut().item_spacing.y = previous;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_told_apart_by_place_length_and_ends_without_reading_its_middle() {
        let long = "line of output\n".repeat(4_096);
        assert_eq!(text_key(&long), text_key(&long));
        // The same bytes somewhere else in memory are another text.
        let copy = long.clone();
        assert_ne!(text_key(&long), text_key(&copy));
        // More output appended in place: a new length, and a new end.
        let mut grown = long.clone();
        let before = text_key(&grown);
        grown.push_str("one more line\n");
        assert_ne!(text_key(&grown), before);
        assert_eq!(text_key(""), text_key(""));
    }
}
