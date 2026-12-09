//! Terminals: the emulated session, its view, inline images, the PTY daemon and drawn box glyphs.

pub(crate) mod box_draw;
pub(crate) mod view;

pub(crate) use tiny_core::terminal::{SelectionType, TermMode, daemon, image, session};

/// Converts the UI theme's terminal [`Palette`](tiny_ui::theme::Palette) into the UI-free
/// [`session::AnsiPalette`] expected by [`session::Terminal`].
pub(crate) fn ansi_palette(p: &tiny_ui::theme::Palette) -> session::AnsiPalette {
    let to_rgb = |c: egui::Color32| session::Rgb {
        r: c.r(),
        g: c.g(),
        b: c.b(),
    };
    session::AnsiPalette {
        foreground: to_rgb(p.foreground),
        background: to_rgb(p.background),
        ansi: p.ansi.map(to_rgb),
    }
}
