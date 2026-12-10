//! The design language: every size the UI uses, in one place, and the few controls every
//! view shares (list rows, icon buttons, tabs, title bars, pills, buttons).
//!
//! Colors come from the [`crate::theme::Theme`], through the egui visuals it sets
//! ([`crate::theme::Theme::visuals`]); this module holds the rest. A view takes its spacing,
//! row height, radius and text sizes from here, so the Source Control list, the file tree,
//! search results and plugin views all look like one product.
//!
//! The grid is 4 points. The sizes people already know from VS Code are kept, as read from
//! its source: rows and the status bar are 22 points high (`ExplorerDelegate.ITEM_HEIGHT`,
//! `StatusbarPart.HEIGHT`), the rail of view icons is 48 wide (`activitybarPart.ts`), and
//! editor tabs and view title rows are 35 high (`TAB_HEIGHT`, `PaneView` header).

mod badge;
mod controls;
pub mod debug_controls;
#[cfg(any(test, feature = "gallery"))]
pub mod gallery;
pub mod glyphs;
mod keycap;
pub mod loader;
pub mod logo;
pub mod long_text;
mod menu;
pub mod motion;
mod paint;
mod status;
mod surface;
mod tab;
pub mod toolbar;

pub use badge::{count_badge, tag, tag_fill, tag_label};
pub use controls::{
    IconButton, button, chosen_fill, danger_button, pill, primary_button, segment, title_bar,
};
pub use keycap::keycaps;
pub use menu::{menu_entry, menu_item, menu_separator, submenu};
pub use motion::Spring;
pub use paint::{
    chat_mark, chevron, focus_outline, focus_ring, hover_fill, label_galley, line_color, list_row,
    list_row_draggable, one_line, padded, paint_centered, paint_left, row_text, selected_fill,
    soft_line_color, tight,
};
pub use status::{
    banner, disclosure_row, elevate, meta_line, morph_pill, segmented, status_colors, status_pill,
    status_pill_width,
};
pub use surface::{
    card, control_backdrop, drop_target, focus_stroke, line, overlay_frame, rail_item, raised_fill,
    soft_line,
};
pub use tab::{TabKind, TabOutput, tab};

use egui::{Context, FontFamily, FontId, TextStyle, Ui, Vec2};

/// The spacing unit. Gaps and paddings are multiples of it.
pub const UNIT: f32 = 4.0;
/// The height of a list row, a small button and the status bar.
pub const ROW: f32 = 22.0;
/// The height of an editor tab, a terminal tab and the title row of a view or panel.
pub const TAB: f32 = 35.0;
/// The narrowest an editor or terminal tab gets.
pub const TAB_MIN: f32 = 80.0;
/// The widest an editor or terminal tab gets; a longer title ends in an ellipsis.
pub const TAB_MAX: f32 = 220.0;
/// The thickness of the accent line that marks the active tab, the active rail item and a
/// selected diff line.
pub const MARK: f32 = 2.0;
/// The corner radius of buttons, rows, pills and dialogs: the soft 6 of the design spec.
pub const RADIUS: u8 = 6;
/// The corner radius of a box that holds other controls (the command center, the active rail
/// item, a floating bar): one step up, so nested corners stay concentric.
pub const RADIUS_LARGE: u8 = RADIUS + 2;
/// The corner radius of a card and of the roomier buttons a conversation offers: a dialog's
/// own radius, so a card reads as a small dialog.
pub const RADIUS_CARD: u8 = RADIUS + 4;
/// The corner radius of a chat bubble, the composer and a hero mark: the roundest box.
pub const RADIUS_BUBBLE: u8 = 2 * RADIUS + 2;
/// How strongly a line of code is washed with a color that says what it is (an added or a
/// removed line of a commit, one side of a merge conflict), of 255: the text stays readable.
pub const LINE_WASH: u8 = 45;
/// The width of a border or a divider.
pub const HAIRLINE: f32 = 1.0;
/// The pen of a mark drawn by hand (a chevron, a check, the send arrow, a loader's arc), so
/// drawn marks weigh the same as the codicons beside them.
pub const GLYPH_STROKE: f32 = 1.5;
/// The width of the rail of view icons, and the height of one of its items.
pub const RAIL: f32 = 48.0;
/// The size of an icon on the rail: VS Code's `ActivitybarPart` `ICON_SIZE`.
pub const RAIL_ICON: f32 = 24.0;
/// How far a nested row is indented per level.
pub const INDENT: f32 = 12.0;
/// The padding inside panels and dialogs.
pub const PAD: i8 = 8;
/// The height of a count pill (the Source Control group counts, search file counts).
pub const PILL_HEIGHT: f32 = 16.0;
/// The corner radius of a count pill: half its height, so its ends are round.
pub const PILL: u8 = 8;
/// The height of the count badge on a rail icon or a panel tab: a count pill's, so every
/// count in the window is one size (16 high, at least as wide, 4 of padding at each side).
pub const BADGE_HEIGHT: f32 = PILL_HEIGHT;
/// The text of the count badge on a rail icon.
pub const BADGE: f32 = 10.0;
/// The side of a square icon button in a title bar, a list row or a tab.
pub const ICON_BUTTON: f32 = 20.0;
/// The size of the glyph in an icon button: codicons are drawn on a 16-point grid, the size
/// VS Code gives them (`codicon.css`), so they stay sharp.
pub const ICON: f32 = 16.0;
/// The height of a primary or dialog button (the commit button, "Trust this folder").
pub const BUTTON: f32 = 26.0;
/// The width kept for the status letter at the right of a Source Control row, so letters
/// line up in one column.
pub const LETTER: f32 = 16.0;
/// A line of code (editor, diff, viewer, commit) as a multiple of its font size: VS Code's
/// `GOLDEN_LINE_HEIGHT_RATIO` (`fontInfo.ts`), 1.5 on macOS and 1.35 elsewhere. A ratio, not a
/// fixed leading, keeps the proportion at every font size.
pub const CODE_LINE_RATIO: f32 = if cfg!(target_os = "macos") { 1.5 } else { 1.35 };
/// The width of a scroll bar while the pointer is on it; at rest it is a thin line.
pub const SCROLL_BAR: f32 = 8.0;
/// The widest the command palette and the other pop-up lists get, frame included; on a
/// narrow window they take [`OVERLAY_SHARE`] of its width (`quickInputController.ts`).
pub const OVERLAY_WIDTH: f32 = 600.0;
pub const OVERLAY_SHARE: f32 = 0.62;
/// The widest a notification toast gets, frame included (`notificationsToasts.ts`).
pub const TOAST_WIDTH: f32 = 450.0;
/// How far below the top of the window the pop-up list opens.
pub const OVERLAY_TOP: f32 = 48.0;
/// The most rows the pop-up list shows before it scrolls.
pub const OVERLAY_ROWS: f32 = 14.0;
/// The narrowest a drop-down menu gets.
pub const MENU_WIDTH: f32 = 200.0;
/// The widest a dialog gets.
pub const DIALOG_WIDTH: f32 = 440.0;
/// The right panel of plugin views: its first width and the widths it may be dragged to.
pub const PLUGIN_PANEL_WIDTH: f32 = 280.0;
pub const PLUGIN_PANEL_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 180.0..=640.0;
/// The bottom panel of plugin views: its first height and the heights it may be dragged to.
pub const PLUGIN_PANEL_HEIGHT: f32 = 180.0;
pub const PLUGIN_PANEL_HEIGHT_RANGE: std::ops::RangeInclusive<f32> = 80.0..=600.0;
/// The divider between two editor panes, and the narrowest a pane gets.
pub const SPLIT_DIVIDER: f32 = 6.0;
pub const SPLIT_MIN_PANE: f32 = 6.0 * toolbar::TARGET;
/// The width of the list of commands on the welcome screen.
pub const WELCOME_WIDTH: f32 = 360.0;

/// How long the pointer rests on a symbol before its hover box is asked for. Not measured
/// against VS Code: short enough to feel at once, long enough not to fire while the pointer
/// crosses text.
pub const HOVER_DELAY: std::time::Duration = std::time::Duration::from_millis(300);
/// How long typing pauses before suggestions are asked for, so a burst asks once; also how
/// long the selected suggestion rests before its details are asked for.
pub const SUGGEST_DELAY: std::time::Duration = std::time::Duration::from_millis(50);
/// The widest and tallest the hover, preview and signature boxes get; longer docs scroll.
pub const POPUP_WIDTH: f32 = 520.0;
pub const POPUP_HEIGHT: f32 = 320.0;
/// The suggestion list: its width, the rows it shows before it scrolls, and the width of the
/// box beside it with the selected item's details.
pub const SUGGEST_WIDTH: f32 = 340.0;
pub const SUGGEST_ROWS: usize = 10;
pub const SUGGEST_DOCS_WIDTH: f32 = 380.0;
/// The underline of a problem: the height of its waves and the width of each half wave (and
/// half the gap between the dots of an information or hint).
pub const WAVE_HEIGHT: f32 = 2.0;
pub const WAVE_STEP: f32 = 2.0;
/// The space between the editor's line numbers and its code: VS Code's line decorations
/// (`10`) plus a little of its folding lane, so numbers do not crowd the text.
pub const GUTTER_GAP: f32 = 14.0;
/// The rows kept in view around a line a go-to, find or reveal scrolls to (VS Code's
/// `cursorSurroundingLines`-style context); a target outside them is centered.
pub const REVEAL_CONTEXT_ROWS: f32 = 3.0;
/// How long a scroll to a revealed line takes (VS Code's smooth reveal is `125 ms`); it
/// snaps under reduced motion.
pub const REVEAL_SECS: f32 = 0.125;

/// Text sizes, in points.
pub const TEXT: f32 = 13.0;
/// Section headings (in capitals), counts and secondary lines.
pub const SMALL: f32 = 11.0;
/// The pitch of wrapped [`SMALL`] text (a toast's or a dialog's body): about 1.45 times its
/// size, so lines of secondary text do not touch.
pub const SMALL_LINE: f32 = 16.0;
/// The text of status bar items.
pub const STATUS_TEXT: f32 = 12.0;
/// Dialog titles.
pub const TITLE: f32 = 16.0;
/// The name on the welcome screen.
pub const HERO: f32 = 26.0;
/// The side of the app's mark under that name in an empty editor: about as wide as the name.
pub const LOGO: f32 = 112.0;

/// The height of one line of code in `font`, and how far its text sits below the line's top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CodeRow {
    pub height: f32,
    pub inset: f32,
}

/// `font`'s line of code: its size times [`CODE_LINE_RATIO`], rounded to whole physical pixels
/// so every line of a view has the same pitch, and never shorter than the font's own row.
pub fn code_row(ui: &Ui, font: &FontId) -> CodeRow {
    let natural = ui.fonts_mut(|fonts| fonts.row_height(font));
    code_row_of(font.size, natural, ui.ctx().pixels_per_point())
}

/// [`code_row`] from the font size, the font's own row height and the display scale.
pub fn code_row_of(size: f32, natural: f32, pixels_per_point: f32) -> CodeRow {
    let snap = |points: f32| (points * pixels_per_point).round() / pixels_per_point;
    let height = snap(size * CODE_LINE_RATIO).max(snap(natural));
    CodeRow {
        height,
        inset: snap((height - natural) / 2.0).max(0.0),
    }
}

/// Converts an item, row, or character count into UI points (`f32`).
#[expect(
    clippy::cast_precision_loss,
    reason = "UI row, column, and pane counts are bounded far below f32's 2^24 exact integer range"
)]
pub const fn points(count: usize) -> f32 {
    count as f32
}

/// Gives egui the sizes above. `code_size` is the settings' size for the terminal, the
/// diff and the editor.
pub fn apply(ctx: &Context, code_size: f32) {
    ctx.all_styles_mut(|style| {
        let proportional = |size| FontId::new(size, FontFamily::Proportional);
        style
            .text_styles
            .insert(TextStyle::Body, proportional(TEXT));
        style
            .text_styles
            .insert(TextStyle::Button, proportional(TEXT));
        style
            .text_styles
            .insert(TextStyle::Small, proportional(SMALL));
        style
            .text_styles
            .insert(TextStyle::Heading, proportional(TITLE));
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::monospace(code_size));

        let spacing = &mut style.spacing;
        spacing.item_spacing = Vec2::new(1.5 * UNIT, UNIT);
        spacing.button_padding = Vec2::new(2.0 * UNIT, 0.75 * UNIT);
        spacing.interact_size.y = ROW;
        spacing.indent = INDENT;
        spacing.menu_margin = (1.5 * UNIT).into();
        spacing.window_margin = (3.0 * UNIT).into();
        // Scroll bars float over the content as a thin line and widen under the pointer.
        spacing.scroll.floating = true;
        spacing.scroll.bar_width = SCROLL_BAR;
        spacing.scroll.floating_allocated_width = 0.0;
        spacing.scroll.dormant_handle_opacity = 0.0;
        // A list, an editor or a terminal stops at its first and last row, as in VS Code:
        // egui's default lets a trackpad pull the rows past the edge and springs them back,
        // which moves text the views lay out by its row.
        spacing.scroll.kinetic.rubber_band = false;
    });
}

#[cfg(test)]
mod tests {
    use super::{CODE_LINE_RATIO, code_row_of};

    /// Hack's own row is 1.164 times its size (ascent 1901 + descent 483 on a 2048 em).
    const HACK_ROW: f32 = 2384.0 / 2048.0;

    #[test]
    fn a_line_of_code_is_the_ratio_of_its_size_on_whole_pixels() {
        for pixels_per_point in [1.0_f32, 2.0] {
            for size in [10.0_f32, 13.0, 18.0] {
                let row = code_row_of(size, size * HACK_ROW, pixels_per_point);
                let pixels = row.height * pixels_per_point;
                assert!(
                    (pixels - pixels.round()).abs() < 1e-4,
                    "{size} pt at {pixels_per_point}x: {pixels} px is not whole"
                );
                let wanted = size * CODE_LINE_RATIO;
                assert!(
                    (row.height - wanted).abs() <= 0.5 / pixels_per_point + 1e-4,
                    "{size} pt: {} pt, wanted about {wanted}",
                    row.height
                );
                let inset_pixels = row.inset * pixels_per_point;
                assert!((inset_pixels - inset_pixels.round()).abs() < 1e-4);
                assert!(row.inset + size * HACK_ROW <= row.height + 1e-4);
            }
        }
    }

    #[test]
    fn a_line_is_never_shorter_than_its_font() {
        // A font whose own row is taller than the ratio asks for keeps its row.
        let row = code_row_of(10.0, 20.0, 2.0);
        assert!((row.height - 20.0).abs() < 1e-4);
        assert!(row.inset.abs() < 1e-4);
    }
}
