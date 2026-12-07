//! A file open read-only, drawn a line at a time.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Align2, Color32, FontId, ScrollArea, Sense, Ui, Vec2};

use crate::editor::highlight::Language;
use crate::look::design;

/// The most characters of one line the viewer draws; the rest of a longer line is cut.
const MAX_LINE_CHARS: usize = 2000;

/// A count of lines or characters as a length in points.
#[expect(
    clippy::cast_precision_loss,
    reason = "a count past 2^24 rounds to a nearby point; no line is drawn that far out"
)]
fn points(count: usize) -> f32 {
    count as f32
}

/// A file open read-only: one too large to edit, or one that is not valid UTF-8 text.
#[derive(Debug)]
pub struct Viewer {
    pub path: PathBuf,
    /// Shared with a background job that colors it again when the plugins change.
    text: Arc<str>,
    /// Where each line starts in `text`.
    starts: Vec<u32>,
    /// The length of the longest line, in bytes: enough to size the horizontal scroll.
    longest: usize,
    /// The language the text is colored in, and for it where each line starts for the
    /// tokenizer (in code, in a block comment, in a long string), so any line can be colored
    /// on its own.
    language: Option<Arc<Language>>,
    states: Option<Vec<crate::editor::highlight::State>>,
    /// A line (1-based) to bring to the top of the view on the next frame.
    pub scroll_to_line: Option<u32>,
}

impl Viewer {
    pub(super) fn new(path: &Path, text: String, language: Option<Arc<Language>>) -> Self {
        let mut starts = vec![0u32];
        let mut longest = 0;
        for (at, _) in text.match_indices('\n') {
            longest = longest.max(at + 1 - *starts.last().unwrap_or(&0) as usize);
            starts.push(
                u32::try_from(at + 1)
                    .expect("invariant: a viewer's text is at most a few times MAX_VIEWER_BYTES"),
            );
        }
        // Text that ends in a newline has no line after it.
        if starts
            .last()
            .is_some_and(|start| *start as usize == text.len())
            && starts.len() > 1
        {
            starts.pop();
        }
        longest = longest.max(text.len() - *starts.last().unwrap_or(&0) as usize);
        let states = language
            .as_deref()
            .map(|language| crate::editor::highlight::line_states(language, &text));
        Self {
            path: path.to_owned(),
            text: text.into(),
            starts,
            longest,
            language,
            states,
            scroll_to_line: None,
        }
    }

    /// Whether the viewer is colored in `language` already.
    pub fn colored_in(&self, language: Option<&Language>) -> bool {
        self.language.as_deref() == language
    }

    /// The work of coloring the text in another language, for a background thread: it
    /// returns what [`Viewer::recolor`] takes. A file this size takes too long for the UI
    /// thread.
    pub fn recolor_job(
        &self,
        language: Option<Arc<Language>>,
    ) -> impl FnOnce() -> Recolored + Send + 'static {
        let text = Arc::clone(&self.text);
        move || Recolored {
            states: language
                .as_deref()
                .map(|language| crate::editor::highlight::line_states(language, &text)),
            language,
            text,
        }
    }

    /// Takes the result of a [`Viewer::recolor_job`]; `false` when it was made for other
    /// text (the file was opened again meanwhile).
    pub fn recolor(&mut self, recolored: Recolored) -> bool {
        if !Arc::ptr_eq(&recolored.text, &self.text) {
            return false;
        }
        self.language = recolored.language;
        self.states = recolored.states;
        true
    }

    pub fn lines(&self) -> usize {
        self.starts.len()
    }

    /// Line `index` (0-based) without its newline.
    pub fn line(&self, index: usize) -> &str {
        let start = self.starts[index] as usize;
        let end = self
            .starts
            .get(index + 1)
            .map_or(self.text.len(), |next| *next as usize);
        self.text[start..end].trim_end_matches(['\n', '\r'])
    }

    pub fn title(&self) -> String {
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("{name} (read-only)")
    }

    /// Draws the file with line numbers. Only the lines in view are laid out.
    pub fn show(&mut self, ui: &mut Ui, text_color: Color32, number_color: Color32) {
        let font: FontId = egui::TextStyle::Monospace.resolve(ui.style());
        let (char_w, text_h) =
            ui.fonts_mut(|fonts| (fonts.glyph_width(&font, '0'), fonts.row_height(&font)));
        let row_h = text_h + design::CODE_LEADING;
        let digits = points(self.lines().to_string().len());
        let gutter = (digits + 2.0) * char_w;
        let shown = points(self.longest.min(MAX_LINE_CHARS + 1));
        let width = gutter + (shown + 2.0) * char_w;
        let previous_spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = ScrollArea::both()
            .id_salt(("viewer", &self.path))
            .auto_shrink(false);
        if let Some(line) = self.scroll_to_line.take() {
            area = area.vertical_scroll_offset(points(line.saturating_sub(1) as usize) * row_h);
        }
        let language = self.language.as_deref();
        let colors = crate::editor::highlight::CodeColors::current(ui);
        area.show_rows(ui, row_h, self.lines(), |ui, range| {
            let width = width.max(ui.available_width());
            for index in range {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::hover());
                let top = rect.top() + design::CODE_LEADING / 2.0;
                ui.painter().text(
                    egui::pos2(rect.left() + gutter - char_w, top),
                    Align2::RIGHT_TOP,
                    index + 1,
                    font.clone(),
                    number_color,
                );
                let line = self.line(index);
                let cut = line.char_indices().nth(MAX_LINE_CHARS).map(|(at, _)| at);
                let text = match cut {
                    Some(at) => format!("{}…", &line[..at]),
                    None => line.to_owned(),
                };
                let state = self
                    .states
                    .as_ref()
                    .and_then(|states| states.get(index).copied())
                    .unwrap_or_default();
                let mut job = egui::text::LayoutJob::default();
                crate::editor::highlight::append_line(
                    &mut job, language, &text, state, &font, &colors,
                );
                let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                ui.painter()
                    .galley(egui::pos2(rect.left() + gutter, top), galley, text_color);
            }
        });
        ui.spacing_mut().item_spacing = previous_spacing;
    }
}

/// A viewer's text colored in another language, made by [`Viewer::recolor_job`].
pub struct Recolored {
    text: Arc<str>,
    language: Option<Arc<Language>>,
    states: Option<Vec<crate::editor::highlight::State>>,
}

impl std::fmt::Debug for Recolored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recolored").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
