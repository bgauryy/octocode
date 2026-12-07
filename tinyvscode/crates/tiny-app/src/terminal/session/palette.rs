//! The terminal's colors: 16 ANSI colors, the xterm 256-color table and dimmed text.

use alacritty_terminal::vte::ansi::{NamedColor, Rgb};

/// The 16 ANSI colors plus default foreground and background, as RGB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub ansi: [Rgb; 16],
    pub foreground: Rgb,
    pub background: Rgb,
}

pub(super) const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

impl Palette {
    pub const DARK: Self = Self {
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
        foreground: rgb(0xcc, 0xcc, 0xcc),
        background: rgb(0x18, 0x18, 0x18),
    };

    pub const LIGHT: Self = Self {
        ansi: [
            rgb(0x00, 0x00, 0x00),
            rgb(0xcd, 0x31, 0x31),
            rgb(0x10, 0x7c, 0x10),
            rgb(0x94, 0x98, 0x00),
            rgb(0x04, 0x51, 0xa5),
            rgb(0xbc, 0x05, 0xbc),
            rgb(0x05, 0x98, 0xbc),
            rgb(0x55, 0x55, 0x55),
            rgb(0x66, 0x66, 0x66),
            rgb(0xcd, 0x31, 0x31),
            rgb(0x14, 0xce, 0x14),
            rgb(0xb5, 0xba, 0x00),
            rgb(0x04, 0x51, 0xa5),
            rgb(0xbc, 0x05, 0xbc),
            rgb(0x05, 0x98, 0xbc),
            rgb(0xa5, 0xa5, 0xa5),
        ],
        foreground: rgb(0x33, 0x33, 0x33),
        background: rgb(0xfb, 0xfb, 0xfb),
    };

    /// The xterm 256-color table: 16 ANSI colors, a 6x6x6 cube, then 24 grays.
    pub(super) fn indexed(&self, index: u8) -> Rgb {
        match index {
            0..=15 => self.ansi[usize::from(index)],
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

    pub(super) fn named(&self, name: NamedColor) -> Rgb {
        match name {
            NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => {
                self.foreground
            }
            NamedColor::Background => self.background,
            NamedColor::DimForeground => dim(self.foreground),
            other => {
                let index = other as usize;
                match index {
                    0..=15 => self.ansi[index],
                    _ => dim(self.ansi[(index.saturating_sub(NamedColor::DimBlack as usize)) % 8]),
                }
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
