//! The diff's colors, mixed from the theme.

use eframe::egui::Color32;

use crate::editor::highlight::CodeColors;
use crate::look::theme::{TEXT_CONTRAST, Theme, contrast, mix};

/// The diff's colors, mixed from the theme so the tints read on any background: a line's
/// fill, a stronger one for its gutter, and stronger still once selected.
pub(super) struct Colors {
    pub(super) added: Color32,
    pub(super) removed: Color32,
    pub(super) added_gutter: Color32,
    pub(super) removed_gutter: Color32,
    pub(super) added_selected: Color32,
    pub(super) removed_selected: Color32,
    /// Line numbers on the gutters of added and removed lines.
    pub(super) added_number: Color32,
    pub(super) removed_number: Color32,
    pub(super) added_sign: Color32,
    pub(super) removed_sign: Color32,
    pub(super) gutter: Color32,
    pub(super) hunk: Color32,
    pub(super) empty: Color32,
    pub(super) number: Color32,
    /// A hunk header's range, on the hunk's tint.
    pub(super) hunk_text: Color32,
    /// Code colors that read on the added and removed tints as well as on the background.
    pub(super) code: CodeColors,
    pub(super) text: Color32,
    pub(super) accent: Color32,
    pub(super) line: Color32,
    /// The view's own background, under lines without a fill.
    pub(super) background: Color32,
}

impl Colors {
    pub(super) fn of(theme: &Theme) -> Self {
        let under = theme.background;
        let tint = if theme.dark { 0.16 } else { 0.12 };
        // A muted green or red (Nord's) mixed as thin as a vivid one reads as grey: the less
        // saturated the color, the more of it goes in, up to 1.8 times.
        let strength = |color: Color32| {
            let (high, low) = (
                color.r().max(color.g()).max(color.b()),
                color.r().min(color.g()).min(color.b()),
            );
            let saturation = f32::from(high - low) / f32::from(high.max(1));
            (0.5 / saturation.max(0.05)).clamp(1.0, 1.8)
        };
        let (added, removed) = (strength(theme.added), strength(theme.removed));
        let over = |color: Color32, amount: f32| mix(under, color, amount);
        let added_gutter = over(theme.added, 1.8 * tint * added);
        let removed_gutter = over(theme.removed, 1.8 * tint * removed);
        // Line numbers stay readable on a tinted gutter (Dracula's bright green): weak text
        // where it reads, else moved toward the text color until it does.
        let number_on = |fill: Color32| {
            [0.0, 0.2, 0.4, 0.6, 0.8, 1.0]
                .into_iter()
                .map(|amount| mix(theme.weak_text, theme.text, amount))
                .find(|color| contrast(*color, fill) >= TEXT_CONTRAST)
                .unwrap_or(theme.text)
        };
        let hunk = over(theme.accent, if theme.dark { 0.10 } else { 0.07 });
        let (added_fill, removed_fill) = (
            over(theme.added, tint * added),
            over(theme.removed, tint * removed),
        );
        // Each code color is moved toward the text until it reaches the text floor on both
        // tints: a keyword that reads on the background can fall short on a removed line.
        let on_tints =
            |color: Color32| theme.text_on(theme.text_on(color, added_fill), removed_fill);
        let base = CodeColors::of(theme);
        let code = CodeColors {
            comment: on_tints(base.comment),
            string: on_tints(base.string),
            number: on_tints(base.number),
            keyword: on_tints(base.keyword),
            ..base
        };
        Self {
            hunk_text: theme.text_on(theme.weak_text, hunk),
            code,
            added: over(theme.added, tint * added),
            removed: over(theme.removed, tint * removed),
            added_gutter,
            removed_gutter,
            added_selected: over(theme.added, 2.8 * tint * added),
            removed_selected: over(theme.removed, 2.8 * tint * removed),
            added_number: number_on(added_gutter),
            removed_number: number_on(removed_gutter),
            added_sign: theme.added,
            removed_sign: theme.removed,
            gutter: mix(under, theme.panel, 0.6),
            hunk,
            empty: mix(under, theme.panel, 0.8),
            number: theme.weak_text,
            text: theme.text,
            accent: theme.accent,
            line: theme.border,
            background: under,
        }
    }
}
