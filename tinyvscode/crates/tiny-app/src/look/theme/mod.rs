//! Themes: the colors of the window, the diff and the terminal.
//!
//! Two are built in. Others are files in `~/.tinyeditor/themes/`: a small TOML format of
//! this app, or a VS Code color theme (`*-color-theme.json`), which is read as data and
//! translated key by key. A color a file does not give falls back to the built-in theme of
//! the same kind (dark or light).

mod color;
pub(crate) mod install;
mod legible;
#[cfg(test)]
mod tests;
mod themes;
mod toml_file;
mod visuals;
mod vscode;

use std::path::Path;

use alacritty_terminal::vte::ansi::Rgb;
use anyhow::{Context as _, Result, bail};
use eframe::egui::Color32;

use crate::terminal::session::Palette;
pub use color::{contrast, mix};
use color::{is_dark, parse_color};
pub use legible::TEXT_CONTRAST;
pub use themes::Themes;

/// The picker's entry that forgets the picked theme.
pub const FOLLOW_SETTINGS: &str = "Follow the settings file";

/// The largest theme file read.
const MAX_THEME_BYTES: u64 = 4 << 20;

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
    /// itself, a mark, is not. Set by `legible`.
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
    /// editor's background, which a terminal palette's yellow on white is not. Set by
    /// [`Theme::with_code`].
    pub code: [Color32; 6],
}

fn rgb(color: Color32) -> Rgb {
    Rgb {
        r: color.r(),
        g: color.g(),
        b: color.b(),
    }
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

    fn base(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    /// Reads a theme file by its extension.
    pub fn load(path: &Path) -> Result<Self> {
        let size = std::fs::metadata(path)
            .with_context(|| format!("could not read {}", path.display()))?
            .len();
        if size > MAX_THEME_BYTES {
            bail!("{} is too large for a theme", path.display());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("could not read {}", path.display()))?;
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let theme = match path.extension().and_then(|ext| ext.to_str()) {
            Some("toml") => Self::from_toml(&text, &stem),
            Some("json" | "jsonc") => Self::from_vscode(&text, &stem),
            _ => bail!("{} is neither .toml nor .json", path.display()),
        };
        theme.with_context(|| format!("{} is not a theme", path.display()))
    }
}
