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
pub use legible::{MARK_CONTRAST, TEXT_CONTRAST};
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

    /// The one color of the app's mark in an empty editor: the background moved a little
    /// toward the text, so the mark shows on a dark and on a light theme and recedes behind
    /// every line of text.
    pub fn watermark(&self) -> Color32 {
        mix(self.background, self.text, WATERMARK)
    }

    pub fn dark() -> Self {
        Self {
            name: "Dark".to_owned(),
            dark: true,
            background: Color32::from_rgb(0x1f, 0x1f, 0x1f),
            panel: Color32::from_rgb(0x18, 0x18, 0x18),
            text: Color32::from_rgb(0xcc, 0xcc, 0xcc),
            weak_text: Color32::from_rgb(0x8b, 0x8b, 0x8b),
            // VS Code Dark Modern's `button.background` and `focusBorder`: white text on it is
            // 4.5:1, where the old #2f81f7 gave 3.9:1.
            accent: Color32::from_rgb(0x00, 0x78, 0xd4),
            // VS Code Dark Modern's `textLink.foreground`: the accent as text is 3.6:1 here.
            link: Color32::from_rgb(0x4d, 0xaa, 0xfc),
            border: Color32::from_rgb(0x2b, 0x2b, 0x2b),
            added: Color32::from_rgb(0x2e, 0xa0, 0x43),
            removed: Color32::from_rgb(0xf8, 0x51, 0x49),
            modified: Color32::from_rgb(0xe2, 0xc0, 0x8d),
            terminal: Palette::DARK,
            code: [Color32::TRANSPARENT; 6],
        }
        .with_code()
    }

    pub fn light() -> Self {
        Self {
            name: "Light".to_owned(),
            dark: false,
            background: Color32::from_rgb(0xff, 0xff, 0xff),
            panel: Color32::from_rgb(0xf6, 0xf6, 0xf6),
            text: Color32::from_rgb(0x2b, 0x2b, 0x2b),
            weak_text: Color32::from_rgb(0x70, 0x70, 0x70),
            accent: Color32::from_rgb(0x09, 0x69, 0xda),
            link: Color32::from_rgb(0x09, 0x69, 0xda),
            border: Color32::from_rgb(0xdd, 0xdd, 0xdd),
            added: Color32::from_rgb(0x1a, 0x7f, 0x37),
            removed: Color32::from_rgb(0xcf, 0x22, 0x2e),
            modified: Color32::from_rgb(0x9a, 0x67, 0x00),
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
