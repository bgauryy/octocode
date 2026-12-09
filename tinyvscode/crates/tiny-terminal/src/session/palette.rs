//! The terminal's colors for the emulator: the UI-free ANSI palette, the xterm 256-color table,
//! and dimmed text.

pub use alacritty_terminal::vte::ansi::Rgb;

use alacritty_terminal::vte::ansi::NamedColor;

/// The 16 ANSI colors plus default foreground and background, independent of any UI toolkit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnsiPalette {
    pub foreground: Rgb,
    pub background: Rgb,
    pub ansi: [Rgb; 16],
}

impl AnsiPalette {
    /// Built-in dark terminal palette matching `tinyeditor`'s default dark theme.
    pub const fn default_dark() -> Self {
        Self {
            foreground: rgb(0xcc, 0xcc, 0xcc),
            background: rgb(0x18, 0x18, 0x18),
            ansi: [
                rgb(0x1e, 0x1e, 0x1e),
                rgb(0xf1, 0x4c, 0x4c),
                rgb(0x23, 0xd1, 0x8b),
                rgb(0xf5, 0xf5, 0x43),
                rgb(0x3b, 0x8e, 0xea),
                rgb(0xd6, 0x70, 0xd6),
                rgb(0x29, 0xb8, 0xdb),
                rgb(0xcc, 0xcc, 0xcc),
                rgb(0x66, 0x66, 0x66),
                rgb(0xf1, 0x4c, 0x4c),
                rgb(0x23, 0xd1, 0x8b),
                rgb(0xf5, 0xf5, 0x43),
                rgb(0x3b, 0x8e, 0xea),
                rgb(0xd6, 0x70, 0xd6),
                rgb(0x29, 0xb8, 0xdb),
                rgb(0xff, 0xff, 0xff),
            ],
        }
    }
}

pub(super) const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

/// The xterm 256-color table: 16 ANSI colors, a 6x6x6 cube, then 24 grays.
pub(super) fn indexed(palette: &AnsiPalette, index: u8) -> Rgb {
    match index {
        0..=15 => palette.ansi[usize::from(index)],
        16..=231 => {
            let i = index - 16;
            let level = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            rgb(level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        232..=255 => {
            let gray = 8 + (index - 232) * 10;
            rgb(gray, gray, gray)
        }
    }
}

pub(super) fn named(palette: &AnsiPalette, name: NamedColor) -> Rgb {
    match name {
        NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => {
            palette.foreground
        }
        NamedColor::Background => palette.background,
        NamedColor::DimForeground => dim(palette.foreground),
        other => {
            let index = other as usize;
            match index {
                0..=15 => palette.ansi[index],
                _ => dim(palette.ansi[(index.saturating_sub(NamedColor::DimBlack as usize)) % 8]),
            }
        }
    }
}

/// Two thirds of each channel.
pub(super) fn dim(color: Rgb) -> Rgb {
    let scale = |c: u8| {
        u8::try_from(u16::from(c) * 2 / 3).expect("invariant: two thirds of a u8 fits a u8")
    };
    rgb(scale(color.r), scale(color.g), scale(color.b))
}
