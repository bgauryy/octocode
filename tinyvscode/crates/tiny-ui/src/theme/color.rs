//! Colors: parsing, mixing, contrast and lightness.

use egui::Color32;

/// `#rgb`, `#rrggbb` or `#rrggbbaa`. Alpha is applied over `under`, since the app draws
/// these colors opaque.
pub fn parse_color(text: &str, under: Color32) -> Option<Color32> {
    let hex = text.trim().strip_prefix('#')?;
    let digit = |at: usize| u8::from_str_radix(hex.get(at..=at)?, 16).ok();
    let pair = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    let (r, g, b, a) = match hex.len() {
        3 => (digit(0)? * 17, digit(1)? * 17, digit(2)? * 17, 255),
        6 => (pair(0)?, pair(2)?, pair(4)?, 255),
        8 => (pair(0)?, pair(2)?, pair(4)?, pair(6)?),
        _ => return None,
    };
    Some(mix(under, Color32::from_rgb(r, g, b), f32::from(a) / 255.0))
}

/// `from` moved toward `to` by `amount` (0 to 1).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a float-to-int `as` saturates, and for `amount` in 0..=1 the channel is in 0..=255"
)]
pub fn mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount) as u8;
    Color32::from_rgb(
        channel(from.r(), to.r()),
        channel(from.g(), to.g()),
        channel(from.b(), to.b()),
    )
}

/// `color` at `alpha` (of 255): a translucent wash over whatever is under it (a drop target,
/// a conflict's side, a changed line).
pub fn tint(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// The WCAG contrast ratio of two colors: 1 for the same color, 21 for black on white.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    fn luminance(color: Color32) -> f32 {
        let channel = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Whether `color` is perceived as dark (using standard 299/587/114 luma weights).
pub fn is_dark(color: Color32) -> bool {
    let brightness =
        u32::from(color.r()) * 299 + u32::from(color.g()) * 587 + u32::from(color.b()) * 114;
    brightness < 128_000
}
