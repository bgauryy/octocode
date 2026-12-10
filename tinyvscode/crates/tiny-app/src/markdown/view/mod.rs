//! Markdown drawn natively: the documentation in language-server pop-ups (hover, completion,
//! signature help) and the agent chat transcript.
//!
//! The text is parsed by `pulldown-cmark` into blocks (paragraphs, headings, list items,
//! quotes, rules and code) once, and the blocks are laid out into galleys once per width.
//! A frame only paints them. Fenced code is colored by the language its fence names, which
//! the caller looks up, so plugin languages work too. Links are drawn as text; hovering one
//! shows where it goes. Chat tables use aligned columns.

mod diagram;
#[cfg(test)]
mod diagram_tests;
mod fence;
mod layout;
mod paint;
mod parse;
#[cfg(test)]
mod streaming_tests;
mod table;
#[cfg(test)]
mod tests;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(test)]
use eframe::egui::Id;
use eframe::egui::text::LayoutJob;
use eframe::egui::{Color32, FontId, Galley, Response, TextStyle, Ui, Vec2};

use tiny_core::grammar::Language;

use crate::editor::highlight::CodeColors;
use crate::markdown::chat::{ChatContent, Picture};
use tiny_ui::design::UNIT;

/// The space between two blocks.
const GAP: f32 = 2.0 * UNIT;
/// The space between two blocks of one list.
const ITEM_GAP: f32 = UNIT;
const CHAT_PROSE_LEADING: f32 = 1.45;
/// How far each level of a list is indented; its marker sits in that column.
const MARKER: f32 = 5.0 * UNIT;
/// How far each level of a quote is indented; its bar sits in that column.
const QUOTE: f32 = 3.0 * UNIT;
/// The padding inside a code block.
const CODE_PAD: f32 = 2.0 * UNIT;
/// The height of a horizontal rule.
const RULE: f32 = 2.0 * UNIT;
/// The lines of code in one galley: a long code block is several, so a frame tessellates only
/// the ones on screen.
const CODE_CHUNK: usize = 200;
/// The most text drawn, in bytes. A language server's documentation is a few KiB; 256 KiB still
/// lays out in a few milliseconds, while megabytes would stall the UI thread. Past it the view
/// shows the start and says how much it left out.
const MAX_TEXT: usize = 256 * 1024;

/// A Markdown text drawn at the available width, with its layout kept between frames.
#[derive(Default)]
pub struct MdView {
    /// The hash of the text and the look its blocks were built with.
    parsed: Option<(u64, Look)>,
    blocks: Vec<Block>,
    /// The width and the pixels per point the galleys were laid out at.
    laid_at: Option<(u32, u32)>,
    laid: Vec<Laid>,
    size: Vec2,
    /// The font atlas fill seen last frame: it drops when egui clears the atlas, and the
    /// galleys, which point into it, are laid out again.
    atlas: f32,
    /// The pass the view was last shown in. The atlas may be cleared while the view is not
    /// shown, unseen by `atlas`, so a view that missed a pass lays out again.
    pass: u64,
    /// How many times the text was parsed and laid out.
    #[cfg(test)]
    builds: (u32, u32),
    /// The block, piece and label id of each piece painted last.
    #[cfg(test)]
    painted: Vec<(usize, usize, Id)>,
}

impl MdView {
    /// Draws `markdown` at the available width; layout is reused while (text hash, width,
    /// theme colors, font) are unchanged. `language_of` gives the language of a code fence's
    /// tag (the first word of its info string, empty for none), for example
    /// `|tag| registry.shared(&fence_path(tag))`.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        markdown: &str,
        language_of: &dyn Fn(&str) -> Option<Arc<Language>>,
    ) -> Response {
        let mut hasher = DefaultHasher::new();
        markdown.hash(&mut hasher);
        self.show_keyed(ui, hasher.finish(), markdown, language_of)
    }

    /// As [`MdView::show`], when the caller already tracks a `key` (such as a request or
    /// message revision) that changes whenever `markdown` changes, avoiding a linear scan per
    /// frame on long documents or message lists.
    pub fn show_keyed(
        &mut self,
        ui: &mut Ui,
        key: u64,
        markdown: &str,
        language_of: &dyn Fn(&str) -> Option<Arc<Language>>,
    ) -> Response {
        self.show_content(ui, key, markdown, language_of, None)
    }

    pub(crate) fn show_chat(
        &mut self,
        ui: &mut Ui,
        key: u64,
        markdown: &str,
        language_of: &dyn Fn(&str) -> Option<Arc<Language>>,
        chat: &mut ChatContent,
    ) -> Response {
        self.show_content(ui, key, markdown, language_of, Some(chat))
    }

    fn show_content(
        &mut self,
        ui: &mut Ui,
        key: u64,
        markdown: &str,
        language_of: &dyn Fn(&str) -> Option<Arc<Language>>,
        chat: Option<&mut ChatContent>,
    ) -> Response {
        let mut look = Look::of(ui);
        look.chat = chat.is_some();
        if look.chat {
            // Syntax colors are contrast-checked on the theme's editor surface.
            look.code_fill = ui.visuals().extreme_bg_color;
            look.inline_fill = tiny_ui::theme::mix(ui.visuals().panel_fill, look.text, 0.09);
        }
        if !matches!(&self.parsed, Some((known, was)) if *known == key && *was == look) {
            let mut blocks = parse::parse(markdown, &look, language_of);
            for (next, old) in blocks.iter_mut().zip(&self.blocks) {
                if let (Some(next), Some(old)) = (&mut next.picture, &old.picture) {
                    next.keep(old);
                }
                if let (Some(next), Some(old)) = (&mut next.diagram, &old.diagram) {
                    next.keep_source_choice(old);
                }
            }
            self.blocks = blocks;
            self.parsed = Some((key, look));
            self.laid_at = None;
            #[cfg(test)]
            {
                self.builds.0 += 1;
            }
        }
        let width = ui.available_width();
        let at = (width.to_bits(), ui.ctx().pixels_per_point().to_bits());
        #[expect(
            clippy::redundant_closure_for_method_calls,
            reason = "the method path is not general over the reader's lifetime"
        )]
        let atlas = ui.ctx().fonts(|fonts| fonts.font_atlas_fill_ratio());
        let pass = ui.ctx().cumulative_pass_nr();
        let missed_a_pass = pass.saturating_sub(self.pass) > 1;
        if self.laid_at != Some(at) || atlas < self.atlas || missed_a_pass {
            self.lay_out(ui, width);
            self.laid_at = Some(at);
            #[cfg(test)]
            {
                self.builds.1 += 1;
            }
        }
        self.atlas = atlas;
        self.pass = pass;
        self.paint(ui, chat)
    }
}

/// A file name the highlighter knows the language of, for the tag of a code fence: `rust`
/// is `x.rs`, `py` is `x.py`, and a tag it does not map is used as the extension.
pub fn fence_path(tag: &str) -> PathBuf {
    let tag = tag.trim().to_ascii_lowercase();
    let extension = match tag.as_str() {
        "" => return PathBuf::from("x"),
        "rust" => "rs",
        "typescript" => "ts",
        "javascript" => "js",
        "python" => "py",
        "golang" => "go",
        "c++" => "cpp",
        "bash" | "shell" | "zsh" => "sh",
        "yml" => "yaml",
        other => other,
    };
    PathBuf::from(format!("x.{extension}"))
}

/// What the blocks are built with: the theme's colors and the fonts. A change of either
/// builds them again.
#[derive(Clone, PartialEq)]
struct Look {
    chat: bool,
    body: FontId,
    code: FontId,
    text: Color32,
    strong: Color32,
    weak: Color32,
    link: Color32,
    code_fill: Color32,
    inline_fill: Color32,
    colors: CodeColors,
}

impl Look {
    fn of(ui: &Ui) -> Self {
        let style = ui.style();
        let visuals = &style.visuals;
        Self {
            chat: false,
            body: TextStyle::Body.resolve(style),
            code: TextStyle::Monospace.resolve(style),
            text: visuals.text_color(),
            strong: visuals.strong_text_color(),
            weak: visuals.weak_text_color(),
            link: visuals.hyperlink_color,
            code_fill: visuals.widgets.inactive.bg_fill,
            inline_fill: visuals.widgets.inactive.bg_fill,
            colors: CodeColors::current(ui),
        }
    }

    fn code_padding(&self) -> f32 {
        CODE_PAD + if self.chat { UNIT } else { 0.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Code,
    Rule,
    Table,
}

/// A block of the text, ready to lay out at any width.
struct Block {
    kind: Kind,
    fence: Option<fence::Header>,
    diagram: Option<diagram::Diagram>,
    picture: Option<Picture>,
    table: Option<table::Table>,
    /// Its text, in pieces drawn one under the other: one for text, one per [`CODE_CHUNK`]
    /// lines for code, none for a rule.
    jobs: Vec<LayoutJob>,
    /// The bullet or number of the list item this block starts.
    marker: Option<LayoutJob>,
    /// The links in the text: their characters and where they go.
    links: Vec<(Range<usize>, String)>,
    /// The lists it is in, outermost first, numbered in the order they start in the text.
    lists: Vec<usize>,
    /// How many quotes it is in.
    quote: u16,
    /// The space above it.
    gap: f32,
}

/// A block laid out at one width.
struct Laid {
    galleys: Vec<Arc<Galley>>,
    marker: Option<Arc<Galley>>,
    /// How far lists and quotes indent it.
    indent: f32,
    top: f32,
    height: f32,
    diagram: bool,
    table: Option<table::LaidTable>,
}
