//! The symbols used on buttons: codicons, from the subset that [`crate::typeface`]
//! bundles. Each must be in that subset, or it draws as an empty box; the test below checks every
//! one. A new symbol needs its code point from codicon.csv and the subset made again
//! (`assets/fonts/README.md`).

pub const STAGE: &str = "\u{ea60}"; // add
pub const NEW: &str = "\u{ea60}"; // add
pub const UNSTAGE: &str = "\u{eb3b}"; // remove
pub const DISCARD: &str = "\u{eae2}"; // discard
pub const OPEN: &str = "\u{ea94}"; // go-to-file
pub const BRANCH: &str = "\u{ea68}"; // source-control
pub const SETTINGS: &str = "\u{eb51}"; // settings-gear
pub const CLOSE: &str = "\u{ea76}"; // close
/// A section or folder that is open; also a menu that drops down.
pub const EXPANDED: &str = "\u{eab4}"; // chevron-down
/// A section or folder that is closed.
pub const COLLAPSED: &str = "\u{eab6}"; // chevron-right
pub const UNSAVED: &str = "\u{ea71}"; // circle-filled
pub const BEHIND: &str = "\u{ea9a}"; // arrow-down
pub const AHEAD: &str = "\u{eaa1}"; // arrow-up
pub const FILES: &str = "\u{eaf0}"; // files
pub const BACK: &str = "\u{ea9b}"; // arrow-left
pub const FORWARD: &str = "\u{ea9c}"; // arrow-right
pub const RELOAD: &str = "\u{eb37}"; // refresh
pub const SEARCH: &str = "\u{ea6d}"; // search
pub const CHECK: &str = "\u{eab2}"; // check
pub const PLUGINS: &str = "\u{eae6}"; // extensions
pub const RESTRICTED: &str = "\u{ea75}"; // lock
/// More actions, in a menu.
pub const MORE: &str = "\u{ea7c}"; // ellipsis
/// Close every open folder of the tree.
pub const COLLAPSE_ALL: &str = "\u{eac5}"; // collapse-all
/// Fetch, pull and push.
pub const SYNC: &str = "\u{ea77}"; // sync
/// End a terminal's shell.
pub const KILL: &str = "\u{ea81}"; // trash
pub const INFO: &str = "\u{ea74}"; // info
/// The notifications in the status bar.
pub const BELL: &str = "\u{eaa2}"; // bell
/// A folder in the Files view, closed and open.
pub const FOLDER: &str = "\u{ea83}"; // folder
pub const FOLDER_OPEN: &str = "\u{eaf7}"; // folder-opened
/// Compact application menu bar button (`☰`).
pub const MENU: &str = "\u{eb94}"; // menu
/// Multi-root `.code-workspace` glyph.
pub const WORKSPACE: &str = "\u{ebdf}"; // folder-library
/// Pinned recent workspace (`★`) and unpinned (`☆`).
pub const PIN: &str = "\u{eba0}"; // pinned
pub const PIN_OFF: &str = "\u{eb2b}"; // pin
/// Live background workspace indicator dot.
pub const ACTIVE_DOT: &str = "\u{eb8a}"; // circle-small-filled
/// Problems in the status bar and the Problems list.
pub const ERROR: &str = "\u{ea87}"; // error
pub const WARNING: &str = "\u{ea6c}"; // warning
/// Previous and next match, hunk or result.
pub const PREVIOUS: &str = "\u{eaa1}"; // arrow-up
pub const NEXT: &str = "\u{ea9a}"; // arrow-down

/// Every symbol, for the design gallery and the test that each has a glyph.
#[cfg(any(test, feature = "gallery"))]
pub const ALL: &[&str] = &[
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
    ERROR,
    WARNING,
    PREVIOUS,
    NEXT,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_a_glyph_in_the_bundled_fonts() {
        let ctx = crate::typeface::test_context();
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
