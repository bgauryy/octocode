//! The symbols used on buttons. Each must exist in the fonts bundled with egui, or it
//! draws as an empty box; the test below checks every one.

pub const STAGE: &str = "+";
pub const NEW: &str = "+";
pub const UNSTAGE: &str = "−";
pub const DISCARD: &str = "⟲";
pub const OPEN: &str = "⮩";
pub const BRANCH: &str = "🔀";
pub const CLOSE: &str = "×";
/// A section or folder that is open; also a menu that drops down.
pub const EXPANDED: &str = "⏷";
/// A section or folder that is closed.
pub const COLLAPSED: &str = "⏵";
pub const UNSAVED: &str = "•";
pub const BEHIND: &str = "⬇";
pub const AHEAD: &str = "⬆";
pub const FILES: &str = "🗀";
pub const BACK: &str = "⬅";
pub const FORWARD: &str = "➡";
pub const RELOAD: &str = "⟳";
pub const SEARCH: &str = "🔍";
pub const CHECK: &str = "✔";
pub const PLUGINS: &str = "🔌";
pub const RESTRICTED: &str = "🔒";
/// More actions, in a menu.
pub const MORE: &str = "…";
/// Close every open folder of the tree.
pub const COLLAPSE_ALL: &str = "⊟";
/// Fetch, pull and push.
pub const SYNC: &str = "🔃";
/// End a terminal's shell.
pub const KILL: &str = "🗑";
pub const INFO: &str = "ℹ";
/// The notifications in the status bar.
pub const BELL: &str = "🔔";
/// A folder in the Files view, closed and open.
pub const FOLDER: &str = "🗀";
pub const FOLDER_OPEN: &str = "🗁";
/// Compact application menu bar button (`☰`).
pub const MENU: &str = "☰";
/// Multi-root `.code-workspace` glyph.
pub const WORKSPACE: &str = "⊞";
/// Pinned recent workspace (`★`) and unpinned (`☆`).
pub const PIN: &str = "★";
pub const PIN_OFF: &str = "☆";
/// Live background workspace indicator dot.
pub const ACTIVE_DOT: &str = "•";

#[cfg(test)]
const ALL: &[&str] = &[
    STAGE,
    NEW,
    UNSTAGE,
    DISCARD,
    OPEN,
    BRANCH,
    CLOSE,
    EXPANDED,
    COLLAPSED,
    UNSAVED,
    BEHIND,
    AHEAD,
    FILES,
    BACK,
    FORWARD,
    RELOAD,
    SEARCH,
    CHECK,
    PLUGINS,
    RESTRICTED,
    MORE,
    COLLAPSE_ALL,
    SYNC,
    KILL,
    INFO,
    BELL,
    FOLDER,
    FOLDER_OPEN,
    MENU,
    WORKSPACE,
    PIN,
    PIN_OFF,
    ACTIVE_DOT,
];

#[cfg(test)]
mod tests {
    use eframe::egui;

    use super::*;

    #[test]
    fn every_icon_has_a_glyph_in_the_bundled_fonts() {
        let ctx = egui::Context::default();
        // One empty frame loads the fonts. Its texture updates have no renderer to go to.
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        for icon in ALL {
            assert!(
                ctx.fonts_mut(|fonts| fonts.has_glyphs(&font, icon)),
                "no glyph for {icon}"
            );
        }
    }
}
