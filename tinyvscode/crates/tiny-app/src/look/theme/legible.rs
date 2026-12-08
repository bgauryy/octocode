//! A contrast floor for every theme, built in or read from a file: a color that would be hard
//! to read on the surfaces it is drawn on is moved toward the text color until it is not.
//!
//! The floors are WCAG 2's: 4.5:1 for text (secondary text included, since it labels counts,
//! paths and section headings at 11 to 12 points) and 3:1 for marks that are not body text
//! (WCAG 1.4.11): the accent line of the active tab and the focus ring, and the added, removed
//! and modified colors of the change list and the diff. VS Code applies the same idea to its
//! terminal (`terminal.integrated.minimumContrastRatio`, 4.5 by default).
//!
//! It runs once, when a theme is made; drawing reads the stored colors.

use eframe::egui::Color32;

use super::{Theme, contrast, mix};

/// The floor for text.
pub const TEXT_CONTRAST: f32 = 4.5;
/// The floor for marks and status colors.
pub const MARK_CONTRAST: f32 = 3.0;
/// How many steps from a color to the text color are tried.
const STEPS: u8 = 20;

/// `color`, or the first mix of it toward `toward` that reaches `ratio` on every one of
/// `surfaces`. `toward` itself when no mix does.
fn lift(color: Color32, toward: Color32, surfaces: &[Color32], ratio: f32) -> Color32 {
    (0..=STEPS)
        .map(|step| mix(color, toward, f32::from(step) / f32::from(STEPS)))
        .find(|candidate| {
            surfaces
                .iter()
                .all(|surface| contrast(*candidate, *surface) >= ratio)
        })
        .unwrap_or(toward)
}

impl Theme {
    /// This theme with every color at or above its floor on the surfaces it is drawn on.
    pub(super) fn legible(mut self) -> Self {
        let surfaces = [self.panel, self.background];
        self.weak_text = lift(self.weak_text, self.text, &surfaces, TEXT_CONTRAST);
        self.accent = lift(self.accent, self.text, &surfaces, MARK_CONTRAST);
        self.link = lift(self.accent, self.text, &surfaces, TEXT_CONTRAST);
        for status in [&mut self.added, &mut self.removed, &mut self.modified] {
            *status = lift(*status, self.text, &surfaces, MARK_CONTRAST);
        }
        self
    }
}
