//! Every font compiled into the binary: Inter for the interface, Hack for code and terminals,
//! and a subset of VS Code's codicons for the symbols. All three are small subsets (86 KiB in
//! all; `assets/fonts/README.md` says where they come from and how to make them again) and egui's
//! own bundled fonts are left out. A character none of them has (other scripts, color emoji) is
//! found on the system at runtime by [`crate::fonts::OsFontProvider`].
//!
//! The codicon font covers only private-use code points, so putting it first changes no other
//! character.

use egui::{Context, FontData, FontDefinitions, FontFamily, FontTweak};

const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-UI.ttf");
const HACK: &[u8] = include_bytes!("../assets/fonts/Hack-code.ttf");
const CODICONS: &[u8] = include_bytes!("../assets/fonts/codicon-ui.ttf");

/// A codicon sits on the baseline and fills the em above it, so it would ride higher than the
/// text beside it. This moves it down to center on the text's capitals.
const ICON_DROP: f32 = 0.14;

/// The font definitions of the interface.
pub fn definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    let icons = FontData::from_static(CODICONS).tweak(FontTweak {
        y_offset_factor: ICON_DROP,
        ..FontTweak::default()
    });
    for (name, data) in [
        ("codicons", icons),
        (
            "CLI providers",
            FontData::from_static(include_bytes!("../assets/fonts/providers.ttf")),
        ),
        ("Inter", FontData::from_static(INTER)),
        ("Hack", FontData::from_static(HACK)),
    ] {
        fonts.font_data.insert(name.to_owned(), data.into());
    }
    let family = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    fonts.families.insert(
        FontFamily::Proportional,
        family(&["codicons", "Inter", "CLI providers", "Hack"]),
    );
    fonts
        .families
        .insert(FontFamily::Monospace, family(&["Hack", "Inter"]));
    fonts
}

/// Gives egui the fonts of the interface. Called once, before the first frame.
pub fn install(ctx: &Context) {
    ctx.set_fonts(definitions());
}

/// A context with the interface's fonts, as the window has them, for tests that lay out text.
#[cfg(any(test, feature = "test-support"))]
pub fn test_context() -> Context {
    let ctx = Context::default();
    install(&ctx);
    ctx
}
