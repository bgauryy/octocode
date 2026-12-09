//! A file open read-only, drawn a line at a time, with line-range selection and bounded copy.

mod index;

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Align2, Color32, FontId, Id, Sense, Ui, Vec2};

use crate::editor::highlight::{Language, State};
#[cfg(test)]
pub use index::CHECKPOINT_STRIDE;
use index::{SparseLineIndex, WindowCache, trim_line_end};
use tiny_ui::design;

/// The most characters of one line the viewer draws; the rest of a longer line is cut.
const MAX_LINE_CHARS: usize = 2000;
/// Maximum bytes copied to the clipboard from a `Viewer` selection (`1 MiB`).
pub const MAX_VIEWER_COPY_BYTES: usize = 1 << 20;

/// A count of lines or characters as a length in points.
#[expect(
    clippy::cast_precision_loss,
    reason = "a count past 2^24 rounds to a nearby point; no line is drawn that far out"
)]
fn points(count: usize) -> f32 {
    count as f32
}

/// Why a viewer's file is read-only, when it is text.
const NOT_EDITABLE: &str = "Read-only: too large to edit here, or not UTF-8 text";
/// Why the outline of a `WebAssembly` module is.
const MODULE_OUTLINE: &str =
    "Read-only: the imports, exports and custom sections of this WebAssembly module";

/// A file open read-only: one too large to edit, one that is not valid UTF-8 text, or a
/// `WebAssembly` module shown as its interface.
#[derive(Debug)]
pub struct Viewer {
    pub path: PathBuf,
    /// Shown above the text: why it cannot be edited.
    pub note: &'static str,
    /// Shared with a background job that colors it again when the plugins change (`0`-copy `String` move).
    text: Arc<String>,
    /// Sparse 256-line byte-offset and syntax-state checkpoints.
    index: SparseLineIndex,
    /// Cached line bounds and lexer states for the currently visible checkpoint span.
    window: Box<WindowCache>,
    /// The length of the longest line, in bytes: enough to size the horizontal scroll.
    pub(super) longest: usize,
    language: Option<Arc<Language>>,
    /// Selected `(anchor, head)` 0-based line indices.
    selection: Option<(usize, usize)>,
    /// A line (1-based) to bring to the top of the view on the next frame.
    pub scroll_to_line: Option<u32>,
}

impl Viewer {
    pub(super) fn new(path: &Path, text: String, language: Option<Arc<Language>>) -> Self {
        let index = SparseLineIndex::build(&text, language.as_deref());
        let longest = index.longest;
        Self {
            path: path.to_owned(),
            note: NOT_EDITABLE,
            text: Arc::new(text),
            index,
            window: Box::default(),
            longest,
            language,
            selection: None,
            scroll_to_line: None,
        }
    }

    /// The interface of the `WebAssembly` module at `path`, as `tiny_core::plugin::outline`
    /// wrote it.
    pub(super) fn module_outline(path: &Path, outline: String) -> Self {
        Self {
            note: MODULE_OUTLINE,
            ..Self::new(path, outline, None)
        }
    }

    /// Whether the viewer is colored in `language` already.
    pub fn colored_in(&self, language: Option<&Language>) -> bool {
        self.language.as_deref() == language
    }

    pub fn recolor_job(
        &self,
        language: Option<Arc<Language>>,
    ) -> impl FnOnce() -> Recolored + Send + 'static {
        let text = Arc::clone(&self.text);
        move || Recolored {
            state_checkpoints: language
                .as_deref()
                .map(|lang| SparseLineIndex::build_state_checkpoints(&text, lang)),
            language,
            text,
        }
    }

    pub fn recolor(&mut self, recolored: Recolored) -> bool {
        if !Arc::ptr_eq(&recolored.text, &self.text) {
            return false;
        }
        self.language = recolored.language;
        self.index
            .set_state_checkpoints(recolored.state_checkpoints);
        self.window.invalidate();
        true
    }

    pub fn lines(&self) -> usize {
        self.index.line_count()
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Scrolls to and selects 1-based `line` (clamped to `1..=lines()`), returning the landed line.
    pub fn goto_line(&mut self, line: u32) -> u32 {
        let max_line = u32::try_from(self.lines().max(1)).unwrap_or(u32::MAX);
        let clamped = line.max(1).min(max_line);
        self.scroll_to_line = Some(clamped);
        if let Ok(idx) = usize::try_from(clamped - 1) {
            self.select_line(idx, false);
        }
        clamped
    }

    /// Line `index` (0-based) without its newline.
    #[cfg(test)]
    pub fn line(&self, index: usize) -> &str {
        self.index.line(&self.text, index)
    }

    pub fn select_line(&mut self, index: usize, extend: bool) {
        if self.lines() == 0 {
            return;
        }
        let clamped = index.min(self.lines() - 1);
        self.selection = match (self.selection, extend) {
            (Some((anchor, _)), true) => Some((anchor, clamped)),
            _ => Some((clamped, clamped)),
        };
    }

    pub fn select_all(&mut self) {
        if self.lines() > 0 {
            self.selection = Some((0, self.lines() - 1));
        }
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
    }

    pub fn selected_range(&self) -> Option<RangeInclusive<usize>> {
        let (a, b) = self.selection?;
        Some(a.min(b)..=a.max(b))
    }

    /// Extracts selected lines up to [`MAX_VIEWER_COPY_BYTES`], returning `(text, truncated)`.
    pub fn selected_text_capped(&self) -> Option<(String, bool)> {
        let range = self.selected_range()?;
        let start_line = *range.start();
        let count = range.end().saturating_sub(start_line) + 1;
        let mut pos = self.index.line_byte_start(&self.text, start_line);
        let bytes = self.text.as_bytes();
        let mut out = String::new();
        let mut truncated = false;

        for i in 0..count {
            if i > 0 {
                if out.len() >= MAX_VIEWER_COPY_BYTES {
                    truncated = true;
                    break;
                }
                out.push('\n');
            }
            let next_pos = bytes
                .get(pos..)
                .and_then(|s| s.iter().position(|&b| b == b'\n'))
                .map_or(bytes.len(), |rel| pos + rel + 1);
            let line = trim_line_end(&self.text[pos..next_pos]);
            let room = MAX_VIEWER_COPY_BYTES.saturating_sub(out.len());
            if line.len() <= room {
                out.push_str(line);
            } else {
                let end = line.floor_char_boundary(room);
                out.push_str(&line[..end]);
                truncated = true;
                break;
            }
            pos = next_pos;
        }
        Some((out, truncated))
    }

    pub fn title(&self) -> String {
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("{name} (read-only)")
    }

    fn handle_shortcuts(&mut self, ui: &Ui) {
        if ui.memory(|m| m.focused().is_some()) {
            return;
        }
        let mut do_copy = false;
        ui.input(|input| {
            if input.key_pressed(egui::Key::Escape) {
                self.clear_selection();
            }
            if input.modifiers.command && input.key_pressed(egui::Key::A) {
                self.select_all();
            }
            if input
                .events
                .iter()
                .any(|ev| matches!(ev, egui::Event::Copy))
                || (input.modifiers.command && input.key_pressed(egui::Key::C))
            {
                do_copy = true;
            }
        });
        if do_copy && let Some((copied, _)) = self.selected_text_capped() {
            ui.ctx().copy_text(copied);
        }
    }

    /// Draws the file with line numbers, row selection, and bounded `Cmd/Ctrl+C` copy.
    pub fn show(&mut self, ui: &mut Ui, text_color: Color32, number_color: Color32) {
        self.handle_shortcuts(ui);
        let font: FontId = egui::TextStyle::Monospace.resolve(ui.style());
        let char_w = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
        let code_row = design::code_row(ui, &font);
        let row_h = code_row.height;
        let digits = points(self.lines().to_string().len());
        let gutter = (digits + 2.0) * char_w;
        let shown = points(self.longest.min(MAX_LINE_CHARS + 1));
        let width = gutter + (shown + 2.0) * char_w;
        let previous_spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;
        let reveal = self
            .scroll_to_line
            .take()
            .map(|line| line.saturating_sub(1) as usize);
        let language = self.language.clone();
        let colors = crate::editor::highlight::CodeColors::current(ui);
        let sel_bg = ui.visuals().selection.bg_fill;
        let shift = ui.input(|i| i.modifiers.shift);
        let config =
            tiny_ui::list::ListConfig::new(Id::unique(("viewer", &self.path)), row_h, self.lines())
                .reveal(reveal)
                .instant_reveal(true)
                .horizontal(true);
        tiny_ui::list::virtual_list_with(ui, config, |ui, range| {
            self.window
                .ensure(&self.index, &self.text, language.as_deref(), &range);
            let width = width.max(ui.available_width());
            for index in range {
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click_and_drag());
                if resp.clicked() || resp.drag_started() {
                    self.select_line(index, shift);
                } else if resp.hovered() && ui.input(|i| i.pointer.primary_down()) {
                    self.select_line(index, true);
                }
                if self
                    .selected_range()
                    .is_some_and(|sel| sel.contains(&index))
                {
                    ui.painter().rect_filled(rect, 0.0, sel_bg);
                }
                let top = rect.top() + code_row.inset;
                ui.painter().text(
                    egui::pos2(rect.left() + gutter - char_w, top),
                    Align2::RIGHT_TOP,
                    index + 1,
                    font.clone(),
                    number_color,
                );
                let (line, state) = self.window.get(&self.text, index);
                let cut = line.char_indices().nth(MAX_LINE_CHARS).map(|(at, _)| at);
                let text = match cut {
                    Some(at) => format!("{}…", &line[..at]),
                    None => line.to_owned(),
                };
                let mut job = egui::text::LayoutJob::default();
                crate::editor::highlight::append_line(
                    &mut job,
                    language.as_deref(),
                    &text,
                    state,
                    &font,
                    &colors,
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
    text: Arc<String>,
    language: Option<Arc<Language>>,
    state_checkpoints: Option<Vec<State>>,
}

impl std::fmt::Debug for Recolored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recolored").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
