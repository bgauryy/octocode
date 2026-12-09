//! Themes: the colors of the window, the diff and the terminal, plus built-in Dark and Light
//! palettes, WCAG contrast lifting, and `egui::Visuals` synthesis.
//!
//! File loading, TOML/VS Code parsing, and `~/.tinyeditor/themes/` management stay in `tiny-app`.

mod color;
mod legible;
mod palette;
#[cfg(test)]
mod tests;
mod visuals;

use egui::Color32;

pub use color::{contrast, is_dark, mix, parse_color, tint};
pub use legible::{MARK_CONTRAST, TEXT_CONTRAST, ink_on};
pub use palette::Palette;

/// How far the app's mark moves from the background toward the text.
const WATERMARK: f32 = 0.16;

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    pub dark: bool,
    /// Behind the editor, the diff and text boxes.
    pub background: Color32,
    /// Behind the side bar, the terminal tabs and the status bar.
    pub panel: Color32,
    pub text: Color32,
    pub weak_text: Color32,
    /// Selection, the active item and the fill of the primary button.
    pub accent: Color32,
    /// The accent as text (links, a command's name): held to the text floor, which the accent
    /// itself, a mark, is not. Set by [`Theme::legible`].
    pub link: Color32,
    pub border: Color32,
    /// Added and removed lines; the diff draws them translucent.
    pub added: Color32,
    pub removed: Color32,
    /// The "M" of a modified file in the change list. Unset in a theme file: the terminal's
    /// yellow.
    pub modified: Color32,
    /// The agent's own color: its thinking wave, its marks, and with [`Theme::accent`] the
    /// shimmer of work in progress ([`Theme::shimmer`]). A mark, held to the mark floor.
    pub ai: Color32,
    pub terminal: Palette,
    /// The terminal's red, green, yellow, blue, magenta and cyan as code is drawn in them
    /// (strings, numbers, keywords, brackets, file icons): held to the text floor on the
    /// editor's background, which a terminal palette's yellow on white is not.
    pub code: [Color32; 6],
}

/// Text on `fill`: white when it reaches the text floor, else whichever of white and black
/// contrasts more (one of the two is at least 4.58:1 on any color).
pub fn readable_on(fill: Color32) -> Color32 {
    let white = contrast(Color32::WHITE, fill);
    if white >= TEXT_CONTRAST || white >= contrast(Color32::BLACK, fill) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

impl Theme {
    /// The color of text drawn on the accent (the commit button, a count badge): white when it
    /// reaches the text floor, as buttons usually have it; else whichever of white and black
    /// contrasts more, which always reaches it (one of the two is at least 4.58:1 on any color).
    pub fn on_accent(&self) -> Color32 {
        readable_on(self.accent)
    }

    /// The two ends of the shimmer that says the agent is at work: the accent, then the
    /// agent's own color.
    pub fn shimmer(&self) -> (Color32, Color32) {
        (self.accent, self.ai)
    }

    /// The one color of the app's mark in an empty editor: the background moved a little
    /// toward the text, so the mark shows on a dark and on a light theme and recedes behind
    /// every line of text.
    pub fn watermark(&self) -> Color32 {
        mix(self.background, self.text, WATERMARK)
    }

    /// The slate dark theme: the editor on slate 900, the side bars a step deeper, the blue
    /// of actions and the violet of the agent.
    pub fn dark() -> Self {
        Self {
            name: "Dark".to_owned(),
            dark: true,
            background: Color32::from_rgb(0x0f, 0x17, 0x2a),
            panel: Color32::from_rgb(0x0b, 0x11, 0x20),
            text: Color32::from_rgb(0xe2, 0xe8, 0xf0),
            weak_text: Color32::from_rgb(0x94, 0xa3, 0xb8),
            // Blue 600: white text on it is 5.2:1, and as a mark it is 3.5:1 on slate 900.
            accent: Color32::from_rgb(0x25, 0x63, 0xeb),
            // Blue 400: the accent as text, 7:1 on slate 900.
            link: Color32::from_rgb(0x60, 0xa5, 0xfa),
            border: Color32::from_rgb(0x1e, 0x29, 0x3b),
            added: Color32::from_rgb(0x10, 0xb9, 0x81),
            removed: Color32::from_rgb(0xf8, 0x71, 0x71),
            modified: Color32::from_rgb(0xf5, 0x9e, 0x0b),
            ai: Color32::from_rgb(0x8b, 0x5c, 0xf6),
            terminal: Palette::DARK,
            code: [Color32::TRANSPARENT; 6],
        }
        .with_code()
    }

    /// The clean light theme: white editor, slate 50 side bars, slate 200 hairlines.
    pub fn light() -> Self {
        Self {
            name: "Light".to_owned(),
            dark: false,
            background: Color32::from_rgb(0xff, 0xff, 0xff),
            panel: Color32::from_rgb(0xf8, 0xfa, 0xfc),
            text: Color32::from_rgb(0x0f, 0x17, 0x2a),
            weak_text: Color32::from_rgb(0x64, 0x74, 0x8b),
            accent: Color32::from_rgb(0x25, 0x63, 0xeb),
            link: Color32::from_rgb(0x25, 0x63, 0xeb),
            border: Color32::from_rgb(0xe2, 0xe8, 0xf0),
            // Emerald 600, red 600 and amber 600: the spec's success, error and warning hues
            // one step darker, so each reaches the mark floor on white and on slate 50.
            added: Color32::from_rgb(0x05, 0x96, 0x69),
            removed: Color32::from_rgb(0xdc, 0x26, 0x26),
            modified: Color32::from_rgb(0xd9, 0x77, 0x06),
            ai: Color32::from_rgb(0x7c, 0x3a, 0xed),
            terminal: Palette::LIGHT,
            code: [Color32::TRANSPARENT; 6],
        }
        .with_code()
    }

    /// The built-in base theme for the given polarity (`Dark` or `Light`).
    pub fn base(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }
}
