//! A tool's request or result, never laid out in full when it is large: the first lines (at
//! most [`PREVIEW_LINES`] and [`PREVIEW_BYTES`]) with a "Show all · N lines · 38 KiB" action
//! that opens the whole text in place, one row per line, laying out only the rows in view, so
//! a 5 MiB result costs a frame what its visible rows cost. Copy always copies the whole
//! text, wherever the view is cut.
use std::sync::Arc;

use egui::{Id, Label, RichText, TextStyle, Ui};
use tiny_ui::design;

/// The most lines and bytes a closed result shows.
pub(super) const PREVIEW_LINES: usize = 12;
pub(super) const PREVIEW_BYTES: usize = 4096;
/// The tallest an opened result gets before it scrolls on its own.
const OPEN_HEIGHT: f32 = 320.0;

/// Where the preview of `text` ends: after [`PREVIEW_LINES`] lines or [`PREVIEW_BYTES`]
/// bytes, whichever comes first, on a character boundary.
pub(super) fn preview_end(text: &str) -> usize {
    let lines = text
        .match_indices('\n')
        .nth(PREVIEW_LINES - 1)
        .map_or(text.len(), |(at, _)| at);
    let mut bytes = PREVIEW_BYTES.min(text.len());
    while !text.is_char_boundary(bytes) {
        bytes -= 1;
    }
    lines.min(bytes)
}

/// `38 KiB`, `5.1 MiB`, `812 B`.
pub(super) fn size_label(bytes: usize) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a size shown to one decimal; f64 is exact far past any result"
    )]
    let size = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.0} KiB", size / 1024.0)
    } else {
        format!("{:.1} MiB", size / (1024.0 * 1024.0))
    }
}

/// The byte offset where each line of `text` starts, kept for the text under `id` while its
/// length stays the same (a running tool's output only grows).
fn line_starts(ui: &Ui, id: Id, text: &str) -> Arc<Vec<usize>> {
    let key = id.with(("line-starts", text.len()));
    if let Some(starts) = ui.data(|d| d.get_temp::<Arc<Vec<usize>>>(key)) {
        return starts;
    }
    let starts: Arc<Vec<usize>> = Arc::new(
        std::iter::once(0)
            .chain(text.match_indices('\n').map(|(at, _)| at + 1))
            .filter(|&at| at < text.len() || at == 0)
            .collect(),
    );
    ui.data_mut(|d| d.insert_temp(key, Arc::clone(&starts)));
    starts
}

/// Shows `text` in the code font, cut to its preview until "Show all" opens it.
pub(super) fn show(ui: &mut Ui, id: Id, text: &str) {
    let end = preview_end(text);
    if end >= text.len() {
        ui.add(
            Label::new(RichText::new(text).monospace().small())
                .wrap()
                .selectable(true),
        );
        return;
    }
    let open_key = id.with("show-all");
    let open = ui.data(|d| d.get_temp::<bool>(open_key)).unwrap_or(false);
    let starts = line_starts(ui, id, text);
    if open {
        let row = ui.text_style_height(&TextStyle::Monospace).min(design::ROW);
        tiny_ui::scroll::vertical()
            .id_salt(id.with("all"))
            .max_height(OPEN_HEIGHT)
            .show_rows(ui, row, starts.len(), |ui, rows| {
                for at in rows {
                    let from = starts[at];
                    let to = starts.get(at + 1).map_or(text.len(), |&next| next);
                    let line = text[from..to].trim_end_matches(['\n', '\r']);
                    ui.add(Label::new(RichText::new(line).monospace().small()).truncate());
                }
            });
    } else {
        ui.add(
            Label::new(RichText::new(&text[..end]).monospace().small())
                .wrap()
                .selectable(true),
        );
    }
    let label = if open {
        "Show less".to_owned()
    } else {
        format!(
            "Show all · {} lines · {}",
            starts.len(),
            size_label(text.len())
        )
    };
    let ink = ui.visuals().hyperlink_color;
    if super::super::action(ui, &label, ink).clicked() {
        ui.data_mut(|d| d.insert_temp(open_key, !open));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_stops_at_its_lines_or_bytes_on_a_character_boundary() {
        let short = "a\nb\nc";
        assert_eq!(preview_end(short), short.len());
        let many = (0..40).fold(String::new(), |mut text, n| {
            use std::fmt::Write as _;
            let _ = writeln!(text, "line {n}");
            text
        });
        let end = preview_end(&many);
        assert_eq!(many[..end].lines().count(), PREVIEW_LINES);
        let wide = "é".repeat(PREVIEW_BYTES);
        let end = preview_end(&wide);
        assert!(end <= PREVIEW_BYTES && wide.is_char_boundary(end) && end > 0);
    }

    #[test]
    fn sizes_read_in_bytes_kib_and_mib() {
        assert_eq!(size_label(812), "812 B");
        assert_eq!(size_label(38 * 1024), "38 KiB");
        assert_eq!(size_label(5 * 1024 * 1024 + 100_000), "5.1 MiB");
    }
}
