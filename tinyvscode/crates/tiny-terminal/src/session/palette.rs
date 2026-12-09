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

/// The least contrast (WCAG 2) of a program's text against the terminal's own background:
/// the floor for text, which VS Code's terminal has by default too
/// (`terminal.integrated.minimumContrastRatio`).
pub const MIN_CONTRAST: f32 = 4.5;
/// How many steps from a color to the foreground are tried.
const LIFT_STEPS: u8 = 20;

/// The WCAG contrast ratio of two colors: 1 for the same color, 21 for black on white.
pub(super) fn contrast(a: Rgb, b: Rgb) -> f32 {
    fn luminance(color: Rgb) -> f32 {
        let channel = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `color` as text on the palette's background: itself when it reaches [`MIN_CONTRAST`]
/// there, else the first mix of it toward the palette's foreground that does, so a color a
/// program picked for a dark terminal reads on a light one and keeps what it can of its hue.
/// The foreground itself when no mix does.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a float-to-int `as` saturates, and a mix of two channels stays in 0..=255"
)]
pub(super) fn readable(palette: &AnsiPalette, color: Rgb) -> Rgb {
    let reads = |candidate: Rgb| contrast(candidate, palette.background) >= MIN_CONTRAST;
    if reads(color) {
        return color;
    }
    let toward = palette.foreground;
    (1..=LIFT_STEPS)
        .map(|step| {
            let amount = f32::from(step) / f32::from(LIFT_STEPS);
            let channel =
                |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount) as u8;
            rgb(
                channel(color.r, toward.r),
                channel(color.g, toward.g),
                channel(color.b, toward.b),
            )
        })
        .find(|candidate| reads(*candidate))
        .unwrap_or(toward)
}

/// A light theme's terminal, for tests: dark text on a near-white ground.
#[cfg(test)]
pub(super) fn light() -> AnsiPalette {
    AnsiPalette {
        foreground: rgb(0x3b, 0x3b, 0x3b),
        background: rgb(0xfb, 0xfb, 0xfb),
        ..AnsiPalette::default_dark()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every color of the xterm table, as text on a dark and on a light ground: one that
    /// reads is left as the program asked for it, any other is moved up to the floor.
    #[test]
    fn a_color_that_reads_is_kept_and_any_other_reaches_the_floor() {
        for palette in [AnsiPalette::default_dark(), light()] {
            let mut lifted = 0;
            for index in 0..=255_u8 {
                let color = indexed(&palette, index);
                let shown = readable(&palette, color);
                if contrast(color, palette.background) >= MIN_CONTRAST {
                    assert_eq!(shown, color, "color {index} already reads");
                } else {
                    lifted += 1;
                    let ratio = contrast(shown, palette.background);
                    assert!(
                        ratio >= MIN_CONTRAST,
                        "color {index} is shown at {ratio:.2}:1"
                    );
                }
            }
            assert!(
                lifted > 0,
                "the table has colors that do not read on this ground"
            );
        }
    }

    /// The green of a prompt made for a dark terminal (color 76) is 1.8:1 on a light ground;
    /// lifted, it is still a green.
    #[test]
    fn a_lifted_color_keeps_its_hue() {
        let palette = light();
        let green = indexed(&palette, 76);
        assert!(contrast(green, palette.background) < 2.0);
        let shown = readable(&palette, green);
        assert!(shown.g > shown.r && shown.g > shown.b, "{shown:?}");
    }
}
